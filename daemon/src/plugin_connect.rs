//! The WordPress plugin's side door: how a plugin running inside the
//! store's own WordPress hands us the WooCommerce key pair it made.
//!
//! Why this exists: the classic Woo flow sends the owner to wc-auth to
//! approve, and WooCommerce posts the keys to us server-to-server. The
//! plugin can do both jobs itself -- it has admin rights, so it generates
//! the key pair directly and hands it over -- which turns "install plugin"
//! into the whole setup. No approval screen, no snippet pasting (the
//! plugin puts the line on the storefront itself).
//!
//! Trust, without a WordPress login on our side: the connect link the
//! console shows carries the site key **and a one-time code** minted when
//! the owner opened that screen. The plugin posts both back with the keys.
//! A code is single-use and short-lived, and the keys are proven against
//! the store before anything is stored -- the same rule as every other
//! connection path. Someone who only knows the public site key (it sits in
//! the snippet) has nothing they can use.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use tiny_http::Request;

use crate::accounts;
use crate::db::Db;
use crate::errors::AppError;
use crate::oauth::{generate_random_token, parse_query};
use crate::telemetry::{json_escape, now_millis};

/// A connect code lives this long. Long enough to install a plugin in,
/// short enough that a pasted-and-forgotten link is worth nothing.
const CODE_TTL_MS: i64 = 30 * 60 * 1000;

/// The body is a small fixed JSON object; anything larger is not the plugin.
const MAX_BODY: usize = 8 * 1024;

fn codes() -> &'static Mutex<HashMap<String, (i64, i64)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (i64, i64)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sweep(now: i64) {
    if let Ok(mut store) = codes().lock() {
        store.retain(|_, (_, expires)| *expires > now);
    }
}

// ------------------------------------------------------------------ start

/// `GET /connect/woo-plugin/start?key=<site key>` -- the console asks for a
/// one-time code to bake into the connect link it shows the owner.
pub fn handle_start(request: &Request, query: &str, db: &Db, owner_emails: &[String]) -> Result<Vec<u8>, AppError> {
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired(
            "Connecting your store is part of a paid plan.".into(),
        ));
    }

    let key = parse_query(query)
        .get("key")
        .cloned()
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, _)) = db.site_by_key(&key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("that store belongs to another account".into()));
    }

    let now = now_millis();
    sweep(now);
    let code = generate_random_token(24);
    codes()
        .lock()
        .map_err(|_| AppError::Internal("code store".into()))?
        .insert(code.clone(), (site_id, now + CODE_TTL_MS));

    Ok(format!(
        "{{\"code\":\"{}\",\"expiresIn\":{}}}",
        json_escape(&code),
        CODE_TTL_MS / 1000
    )
    .into_bytes())
}

// ------------------------------------------------------------------ intake

/// `example.com/path` -> host, lowercased, scheme and path gone. The plugin
/// sends its own site's address; only the host part matters here.
fn host_of(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    let s = s.strip_prefix("https://").unwrap_or(&s);
    let s = s.strip_prefix("http://").unwrap_or(s);
    s.split('/').next().unwrap_or("").trim_end_matches('.').to_string()
}

fn same_site(host: &str, domain: &str) -> bool {
    host == domain || host == format!("www.{domain}")
}

/// `POST /connect/woo-plugin` -- the plugin hands over the key pair it made.
pub fn handle_intake(request: &mut Request, db: &Db, app_url: &str) -> Result<Vec<u8>, AppError> {
    use std::io::Read;
    let mut raw = String::new();
    request
        .as_reader()
        .take(MAX_BODY as u64)
        .read_to_string(&mut raw)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| AppError::BadRequest("that isn't what we were expecting".into()))?;

    let site_key = v.get("key").and_then(|x| x.as_str()).unwrap_or("").trim();
    let code = v.get("code").and_then(|x| x.as_str()).unwrap_or("").trim();
    let site_url = v.get("site_url").and_then(|x| x.as_str()).unwrap_or("").trim();
    let consumer_key = v.get("consumer_key").and_then(|x| x.as_str()).unwrap_or("").trim();
    let consumer_secret = v.get("consumer_secret").and_then(|x| x.as_str()).unwrap_or("").trim();

    if site_key.is_empty() || code.is_empty() {
        return Err(AppError::BadRequest("missing key or code".into()));
    }
    if consumer_key.is_empty() || consumer_secret.is_empty() {
        return Err(AppError::BadRequest("the keys came through empty".into()));
    }

    let Some((site_id, domain)) = db.site_by_key(site_key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    // The code must be ours, for this site, and never used before.
    let now = now_millis();
    sweep(now);
    let claimed = codes()
        .lock()
        .map_err(|_| AppError::Internal("code store".into()))?
        .remove(code);
    match claimed {
        Some((expected, expires)) if expected == site_id && expires > now => {}
        _ => return Err(AppError::Unauthorized("that connect code isn't valid any more".into())),
    }

    // The plugin lives inside the store it says it's from.
    let host = host_of(site_url);
    if host.is_empty() || !same_site(&host, &domain) {
        return Err(AppError::BadRequest(
            "That web address doesn't match this store.".into(),
        ));
    }

    // Prove it before keeping it -- the store must answer a real read.
    crate::woo::keys_work_on("WooCommerce", &domain, consumer_key, consumer_secret)?;

    db.put_site_connection(site_id, "WooCommerce", consumer_key, consumer_secret, Some("read_write"), now)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Hand the plugin its measurement line -- byte-for-byte the same line
    // the console shows, so there is exactly one shape of it anywhere.
    let line = format!(
        "<script src=\"{}/t.js\" data-key=\"{}\" defer></script>",
        app_url.trim_end_matches('/'),
        json_escape(site_key)
    );

    tracing::info!(store = %domain, "woo store connected by WordPress plugin");
    Ok(format!("{{\"ok\":true,\"line\":\"{}\"}}", json_escape(&line)).into_bytes())
}

/// The plugin ZIP, built from `wordpress-plugin/` and embedded at compile
/// time, so the console's download button never points at a dead link.
pub const PLUGIN_ZIP: &[u8] = include_bytes!("assets/gaugedata-connect.zip");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_strip_scheme_and_path() {
        assert_eq!(host_of("https://shop.example/wp-admin/"), "shop.example");
        assert_eq!(host_of("HTTP://Shop.Example"), "shop.example");
        assert_eq!(host_of("shop.example"), "shop.example");
    }

    #[test]
    fn a_site_may_lose_or_keep_its_www() {
        assert!(same_site("shop.example", "shop.example"));
        assert!(same_site("www.shop.example", "shop.example"));
        assert!(!same_site("evil.example", "shop.example"));
        assert!(!same_site("shop.example.evil.com", "shop.example"));
    }

    #[test]
    fn a_code_is_good_once_and_names_its_site() {
        let now = now_millis();
        codes()
            .lock()
            .unwrap()
            .insert("once".into(), (7, now + 1000));
        assert_eq!(codes().lock().unwrap().remove("once"), Some((7, now + 1000)));
        assert_eq!(codes().lock().unwrap().remove("once"), None, "replayed");
    }

    #[test]
    fn an_expired_code_is_swept_away() {
        let now = now_millis();
        codes().lock().unwrap().insert("stale".into(), (7, now - 1));
        sweep(now);
        assert!(codes().lock().unwrap().get("stale").is_none());
    }
}
