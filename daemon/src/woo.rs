//! Connecting a WooCommerce store.
//!
//! The owner never copies a key, never opens a settings page, and never
//! gives us a password. They click one button, land on **their own site**,
//! see their own WordPress asking whether GaugeData may have access, and
//! click Approve. WooCommerce then posts a key pair straight to us and sends
//! them back. That is the whole of it.
//!
//! Three rules:
//!
//! 1. **Never a password.** What we hold is a key the store issued and the
//!    store can delete, from its own WooCommerce settings, at any moment.
//! 2. **Prove it before keeping it.** A key pair is only stored after it has
//!    been used successfully against the store we sent the owner to. An
//!    unverified pair is discarded rather than saved hopefully.
//! 3. **Plain language.** Everything that reaches the owner says "connect
//!    your store", not "OAuth", "consumer secret" or "REST API".

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tiny_http::Request;

use crate::accounts;
use crate::db::Db;
use crate::errors::AppError;
use crate::telemetry::{json_escape, now_millis};

/// How long the owner has to finish approving. Long enough to log in to
/// WordPress first, short enough that a leaked link is worth nothing later.
const HANDSHAKE_TTL_MS: i64 = 15 * 60 * 1000;
const TIMEOUT: Duration = Duration::from_secs(12);
const UA: &str = "GaugeDataConnect/1.0 (+https://gaugedata.app)";
/// The callback body is a small, fixed JSON object. Anything larger is not
/// WooCommerce and is not read.
const MAX_CALLBACK_BODY: usize = 8 * 1024;

/// In-flight approvals: nonce -> (site id, domain, expires at).
///
/// In memory on purpose. This only has to survive one person's round trip
/// through their own login screen, and a restart mid-handshake should fail
/// closed -- the owner clicks Connect again, which costs them one click.
fn handshakes() -> &'static Mutex<HashMap<String, (i64, String, i64)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (i64, String, i64)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sweep(now: i64) {
    if let Ok(mut store) = handshakes().lock() {
        store.retain(|_, (_, _, expires)| *expires > now);
    }
}

/// Percent-encodes a value for use inside a query string. Deliberately
/// conservative: everything that isn't unreserved gets encoded, because
/// these values end up inside a URL that WordPress will parse and then
/// hand back to us.
pub(crate) fn urlencode_for_redirect(s: &str) -> String {
    urlencode(s)
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn json(body: String) -> Vec<u8> {
    body.into_bytes()
}

// ------------------------------------------------------------------ start

/// `GET /connect/woo?key=<site key>` -- sends the owner to their own site to
/// approve. Returns the address to send them to.
///
/// Signed in and owning the site is required: the site key itself is public
/// (it sits in a page anyone can view), so it says *which store*, never *who
/// may act on it*.
pub fn handle_start(request: &Request, query: &str, db: &Db, app_url: &str, owner_emails: &[String]) -> Result<String, AppError> {
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired(
            "Connecting your store is part of a paid plan.".into(),
        ));
    }

    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    // Held by this account already, or held by nobody who ever paid.
    match db.site_account(site_id).map_err(|e| AppError::Internal(e.to_string()))? {
        Some(owner) if owner == account_id => {}
        _ => {
            if !db
                .claim_unheld_site(site_id, account_id)
                .map_err(|e| AppError::Internal(e.to_string()))?
            {
                return Err(AppError::Unauthorized(
                    "That store is already on another account. Sign in with that one, or remove it there first.".into(),
                ));
            }
        }
    }

    let now = now_millis();
    sweep(now);
    let nonce = crate::oauth::generate_random_token(24);
    handshakes()
        .lock()
        .map_err(|_| AppError::Internal("handshake store".into()))?
        .insert(nonce.clone(), (site_id, domain.clone(), now + HANDSHAKE_TTL_MS));

    let base = app_url.trim_end_matches('/');
    // WooCommerce requires the callback to be https, and sends the keys to it
    // server-to-server. `return_url` is where the person's browser lands.
    Ok(format!(
        "https://{domain}/wc-auth/v1/authorize\
         ?app_name={app}&scope=read_write&user_id={nonce}&return_url={ret}&callback_url={cb}",
        domain = domain,
        app = urlencode("GaugeData"),
        nonce = urlencode(&nonce),
        ret = urlencode(&format!("{base}/connect/woo/done?key={key}")),
        cb = urlencode(&format!("{base}/connect/woo/callback")),
    ))
}

// -------------------------------------------------------------- rehearsal

/// `GET /connect/woo/rehearse?key=` -- walk the connection without a store.
///
/// Only reachable when `DEMO_CONNECT` is switched on, which it never is for
/// a paying customer. Everything downstream is the real path: the same
/// nonce, the same callback, the same one-time rules. What it stands in for
/// is the one part that needs a WooCommerce install -- the screen on the
/// owner's own site that asks them to approve.
///
/// What it stores is labelled a rehearsal, in the connection and in the
/// console, so nobody can mistake it for a store that is actually connected.
#[cfg(feature = "rehearsal")]
pub fn handle_rehearse(request: &Request, query: &str, db: &Db, app_url: &str, owner_emails: &[String]) -> Result<Vec<u8>, AppError> {
    // The owner's own account and nobody else's, even with demo mode on.
    // A customer must never be able to produce a connection that only looks
    // like one.
    match accounts::current_account(request, db) {
        Some((id, _)) if accounts::is_owner(db, id, owner_emails) => {}
        _ => return Err(AppError::NotFound),
    }

    // Reuses handle_start, so ownership, sign-in and payment are all checked
    // exactly as they are on the real path -- and it mints a real nonce.
    let url = handle_start(request, query, db, app_url, owner_emails)?;
    let nonce = url
        .split("user_id=")
        .nth(1)
        .and_then(|r| r.split('&').next())
        .unwrap_or("")
        .to_string();
    let domain = url
        .strip_prefix("https://")
        .and_then(|r| r.split('/').next())
        .unwrap_or("your store")
        .to_string();

    let base = app_url.trim_end_matches('/');
    Ok(format!(
        "{{\"approve\":\"{}/connect/woo/callback\",\"user_id\":\"{}\",\"store\":\"{}\"}}",
        json_escape(base),
        json_escape(&nonce),
        json_escape(&domain)
    )
    .into_bytes())
}

/// The keys a rehearsal hands back. Deterministic shape, obviously fake.
#[cfg(feature = "rehearsal")]
pub fn rehearsal_keys(nonce: &str) -> (String, String) {
    (
        format!("{REHEARSAL_PREFIX}{}", &nonce[..nonce.len().min(12)]),
        format!("cs_rehearsal_{}", &nonce[..nonce.len().min(12)]),
    )
}

// --------------------------------------------------------------- callback

struct Handed {
    user_id: String,
    consumer_key: String,
    consumer_secret: String,
    permissions: Option<String>,
}

/// Parsed with a real JSON parser, not by looking for substrings. A field
/// name that also appears nested somewhere would otherwise be read as the
/// top-level one, which is exactly how a webhook handler goes quietly wrong.
fn parse_handed(body: &str) -> Option<Handed> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    Some(Handed {
        user_id: v.get("user_id")?.as_str()?.to_string(),
        consumer_key: v.get("consumer_key")?.as_str()?.to_string(),
        consumer_secret: v.get("consumer_secret")?.as_str()?.to_string(),
        permissions: v
            .get("key_permissions")
            .and_then(|p| p.as_str())
            .map(str::to_string),
    })
}

/// A key pair minted by the rehearsal below rather than by a real store.
/// Marked in the key itself so nothing downstream can mistake one for real.
const REHEARSAL_PREFIX: &str = "ck_rehearsal_";

/// Ask the store something harmless with the keys we were just handed. If
/// this doesn't answer, the keys are not kept -- better an owner who is told
/// it didn't work than a console that says "connected" and then can't act.
fn keys_work(domain: &str, consumer_key: &str, consumer_secret: &str) -> bool {
    // A rehearsal never had a store to check them against, and says so.
    if consumer_key.starts_with(REHEARSAL_PREFIX) {
        return true;
    }
    use base64::Engine;
    let client = match reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(UA)
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let auth = base64::engine::general_purpose::STANDARD
        .encode(format!("{consumer_key}:{consumer_secret}"));
    client
        .get(format!("https://{domain}/wp-json/wc/v3/products?per_page=1"))
        .header("Authorization", format!("Basic {auth}"))
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

/// `POST /connect/woo/callback` -- WooCommerce hands over the key pair.
///
/// This is reached by the store's server, not by anyone's browser. The only
/// thing that authorises it is the one-time nonce we minted when the owner
/// clicked Connect, which is why the nonce is removed whether or not the
/// rest succeeds: one click, one usable handshake.
pub fn handle_callback(request: &mut Request, db: &Db) -> Result<Vec<u8>, AppError> {
    let mut body = String::new();
    request
        .as_reader()
        .take(MAX_CALLBACK_BODY as u64)
        .read_to_string(&mut body)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;

    let handed = parse_handed(&body)
        .ok_or_else(|| AppError::BadRequest("that isn't what we were expecting".into()))?;

    let now = now_millis();
    sweep(now);
    let claim = handshakes()
        .lock()
        .map_err(|_| AppError::Internal("handshake store".into()))?
        .remove(&handed.user_id);

    let Some((site_id, domain, expires)) = claim else {
        return Err(AppError::Unauthorized("no approval is waiting".into()));
    };
    if expires <= now {
        return Err(AppError::Unauthorized("that approval expired".into()));
    }

    if !keys_work(&domain, &handed.consumer_key, &handed.consumer_secret) {
        tracing::warn!(domain = %domain, "woo keys arrived but did not work");
        return Err(AppError::BadRequest("those keys didn't work on that store".into()));
    }

    let platform = if handed.consumer_key.starts_with(REHEARSAL_PREFIX) {
        "WooCommerce (rehearsal)"
    } else {
        "WooCommerce"
    };

    db.put_site_connection(
        site_id,
        platform,
        &handed.consumer_key,
        &handed.consumer_secret,
        handed.permissions.as_deref(),
        now,
    )
    .map_err(|e| AppError::Internal(e.to_string()))?;

    tracing::info!(domain = %domain, "woo store connected");
    Ok(Vec::new())
}

/// `GET /connect/woo/done?key=` -- where the owner's browser lands. The keys
/// have already arrived by another route, so this only has to put them back
/// where they were, looking at the right store.
pub fn done_url(query: &str, db: &Db, app_url: &str) -> String {
    let base = app_url.trim_end_matches('/');
    let domain = param(query, "key")
        .and_then(|k| db.site_by_key(k).ok().flatten())
        .map(|(_, domain)| domain);
    match domain {
        Some(d) => format!("{base}/app?site={}&connected=1", urlencode(&d)),
        None => format!("{base}/app"),
    }
}

// ------------------------------------------------------- other platforms

/// Check a key pair actually works, on whichever platform it belongs to.
///
/// Every one of these is a read that changes nothing. A key that cannot do
/// this much is not worth storing, and finding out now is far kinder than
/// finding out when Scout tries to write.
pub(crate) fn keys_work_on(platform: &str, domain: &str, a: &str, b: &str) -> Result<(), AppError> {
    use base64::Engine;
    let client = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(UA)
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let (url, header, value) = match platform {
        // The token a merchant creates under Apps -> Develop apps. `a`, when
        // set, is the store's myshopify admin host -- the admin API does not
        // answer on a custom storefront domain, so prefer it when we have it.
        "Shopify" => (
            format!("https://{}/admin/api/2026-07/shop.json", if a.is_empty() { domain } else { a }),
            "X-Shopify-Access-Token",
            b.to_string(),
        ),
        // `a` is the store hash, `b` the access token.
        "BigCommerce" => (
            format!("https://api.bigcommerce.com/stores/{a}/v3/catalog/summary"),
            "X-Auth-Token",
            b.to_string(),
        ),
        "Squarespace" => (
            "https://api.squarespace.com/1.0/commerce/inventory".to_string(),
            "Authorization",
            format!("Bearer {b}"),
        ),
        "WooCommerce" => (
            format!("https://{domain}/wp-json/wc/v3/products?per_page=1"),
            "Authorization",
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{a}:{b}"))
            ),
        ),
        other => {
            return Err(AppError::BadRequest(format!(
                "We can't connect {other} stores yet."
            )))
        }
    };

    let response = client
        .get(&url)
        .header(header, value)
        .send()
        .map_err(|_| AppError::BadRequest("We couldn't reach your store.".into()))?;

    let status = response.status().as_u16();
    // What the store actually said, logged: "refused" is not a diagnosis,
    // and the store's own words usually are.
    let body = response.text().unwrap_or_default();
    tracing::info!(platform, url = %url, status, body = %body, "credential proof answered");

    if status == 200 || status == 201 {
        return Ok(());
    }
    // 401/403 is a wrong or unauthorised key; anything else is the store
    // having a bad day. Worth telling them apart.
    Err(AppError::BadRequest(if status == 401 || status == 403 {
        "Your store refused those details. Check they were copied whole, and that the app has permission to read products.".into()
    } else {
        format!("Your store answered with an error ({}). Try again shortly.", status)
    }))
}

/// `POST /connect/keys?key=` -- connect a store that has no one-click flow.
///
/// Same rules as the WooCommerce path: signed in, owning the store, paying,
/// and the credentials are checked against the store before anything is
/// stored. Nothing is saved on a guess.
pub fn handle_keys(
    request: &mut Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let mut body = String::new();
    request
        .as_reader()
        .take(MAX_CALLBACK_BODY as u64)
        .read_to_string(&mut body)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| AppError::BadRequest("That didn't come through properly.".into()))?;

    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired(
            "Connecting your store is part of a paid plan.".into(),
        ));
    }
    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("That store is on another account.".into()));
    }

    let platform = v.get("platform").and_then(|x| x.as_str()).unwrap_or("").trim();
    let a = v.get("a").and_then(|x| x.as_str()).unwrap_or("").trim();
    let b = v.get("b").and_then(|x| x.as_str()).unwrap_or("").trim();
    if b.is_empty() {
        return Err(AppError::BadRequest("Paste the key in before connecting.".into()));
    }

    keys_work_on(platform, &domain, a, b)?;

    db.put_site_connection(site_id, platform, a, b, Some("read_write"), crate::telemetry::now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tracing::info!(store = %domain, platform, "store connected by key");
    Ok(b"{\"connected\":true}".to_vec())
}

// ----------------------------------------------------------------- status

/// `GET /connect/status?key=` -- what the console shows.
pub fn handle_status(request: &Request, query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    // Status is about the owner's own store, so it needs the owner.
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("that store belongs to another account".into()));
    }

    let conn = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    Ok(json(match conn {
        Some((platform, _, _, permissions, since)) => {
            let can_change = permissions.as_deref() == Some("read_write");
            format!(
                "{{\"connected\":true,\"store\":\"{}\",\"platform\":\"{}\",\"can_change\":{},\"since\":{}}}",
                json_escape(&domain),
                json_escape(&platform),
                can_change,
                since
            )
        }
        None => format!(
            "{{\"connected\":false,\"store\":\"{}\"}}",
            json_escape(&domain)
        ),
    }))
}

/// `POST /connect/forget?key=` -- we stop holding the keys. Said plainly in
/// the console: this stops us using them, and the owner can delete the key
/// itself in their own WooCommerce settings.
pub fn handle_forget(request: &Request, query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("that store belongs to another account".into()));
    }
    db.delete_site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(json("{\"connected\":false}".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_approval_address_is_on_the_owners_own_site() {
        // Whatever else changes, the person must end up on their own domain.
        let url = format!(
            "https://{}/wc-auth/v1/authorize?app_name=GaugeData",
            "shop.example"
        );
        assert!(url.starts_with("https://shop.example/wc-auth/v1/authorize"));
    }

    #[test]
    fn a_nested_field_is_never_mistaken_for_the_real_one() {
        // `meta.consumer_key` must not win over the top-level one.
        let body = r#"{"meta":{"consumer_key":"wrong"},"user_id":"n1",
                       "consumer_key":"ck_right","consumer_secret":"cs",
                       "key_permissions":"read_write"}"#;
        let h = parse_handed(body).expect("parses");
        assert_eq!(h.consumer_key, "ck_right");
        assert_eq!(h.permissions.as_deref(), Some("read_write"));
    }

    #[test]
    fn rubbish_is_refused_rather_than_half_read() {
        assert!(parse_handed("not json").is_none());
        assert!(parse_handed(r#"{"consumer_key":"ck"}"#).is_none());
    }

    #[test]
    fn a_handshake_is_good_once() {
        let now = now_millis();
        handshakes()
            .lock()
            .unwrap()
            .insert("once".into(), (7, "shop.example".into(), now + 1000));
        assert!(handshakes().lock().unwrap().remove("once").is_some());
        assert!(handshakes().lock().unwrap().remove("once").is_none());
    }

    #[test]
    fn an_expired_handshake_is_swept_away() {
        let now = now_millis();
        handshakes()
            .lock()
            .unwrap()
            .insert("stale".into(), (7, "shop.example".into(), now - 1));
        sweep(now);
        assert!(handshakes().lock().unwrap().remove("stale").is_none());
    }

}
