//! One-click connection for Shopify and BigCommerce stores.
//!
//! The Woo flow (woo.rs) is the model: the owner never copies a key. They
//! click one button here, land on **their own platform's** approval screen,
//! and the platform hands us a token. Everything after that is ours to do:
//! verify the token, put the measurement line on their storefront through
//! the platform's own injection API, and store the credential the same way
//! a pasted key would be -- one row in `site_connections`, so Scout and the
//! Live Discount work identically no matter how the store was connected.
//!
//! Two rules carried over from the Woo flow:
//!
//! 1. **Prove it before keeping it.** The token is used successfully
//!    against the store before anything is stored.
//! 2. **The embedded app is a different tenant.** These routes never touch
//!    the `shops` table or the `/auth/*` routes -- they only read the app's
//!    client credentials. A standalone connection and an embedded install
//!    can coexist without either knowing about the other.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tiny_http::Request;

use crate::accounts;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::oauth::{generate_random_token, parse_query, verify_callback_hmac};
use crate::telemetry::now_millis;

const TIMEOUT: Duration = Duration::from_secs(15);
const UA: &str = "GaugeDataConnect/1.0 (+https://gaugedata.app)";

/// How long the owner has to finish approving, same reasoning as the Woo
/// handshake: long enough to log in, short enough that a leaked link is
/// worth nothing.
const HANDSHAKE_TTL_MS: i64 = 15 * 60 * 1000;

/// In-flight approvals: state nonce -> (site id, site domain, expires).
/// In memory on purpose, like the Woo handshake store.
fn handshakes() -> &'static Mutex<HashMap<String, (i64, String, i64)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (i64, String, i64)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sweep(now: i64) {
    if let Ok(mut store) = handshakes().lock() {
        store.retain(|_, (_, _, expires)| *expires > now);
    }
}

fn client() -> Result<reqwest::blocking::Client, AppError> {
    reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(UA)
        .build()
        .map_err(|e| AppError::Internal(format!("connect client: {e}")))
}

/// Everything the start handlers need, checked the once, up front: signed
/// in, paying, and the store theirs (or claimable by them). Same rules and
/// the same words as the Woo path, because they are the same question.
fn connectable_site(request: &Request, query: &str, db: &Db, owner_emails: &[String]) -> Result<(i64, String), AppError> {
    let key = parse_query(query)
        .get("key")
        .cloned()
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired(
            "Connecting your store is part of a paid plan.".into(),
        ));
    }

    let Some((site_id, domain)) = db.site_by_key(&key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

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

    Ok((site_id, domain))
}

/// Mint a nonce and remember which site it is for.
fn begin(site_id: i64, domain: &str) -> Result<String, AppError> {
    let now = now_millis();
    sweep(now);
    let state = generate_random_token(24);
    handshakes()
        .lock()
        .map_err(|_| AppError::Internal("handshake store".into()))?
        .insert(state.clone(), (site_id, domain.to_string(), now + HANDSHAKE_TTL_MS));
    Ok(state)
}

/// Claim a nonce back. One click, one usable handshake.
fn claim(state: &str) -> Option<(i64, String)> {
    let now = now_millis();
    sweep(now);
    let mut store = handshakes().lock().ok()?;
    match store.remove(state) {
        Some((site_id, domain, expires)) if expires > now => Some((site_id, domain)),
        _ => None,
    }
}

/// Where the owner lands afterwards: back at the console, looking at their
/// store, with the connected note showing.
fn back_to_console(app_url: &str, domain: &str) -> String {
    format!(
        "{}/app?site={}&connected=1",
        app_url.trim_end_matches('/'),
        crate::woo::urlencode_for_redirect(domain)
    )
}

fn percent_encode(s: &str) -> String {
    // A scope list only ever contains letters, underscores, commas and
    // spaces; the space is the one thing that must be encoded.
    s.replace(' ', "%20")
}

// ------------------------------------------------------------------ Shopify

/// The scopes a standalone Shopify connection needs: read and write the
/// catalogue (Scout's fills), discounts (the Live Discount -- price rules
/// plus the modern discounts grant, and `write_discount_codes` is not a
/// scope however much it sounds like one), and the storefront script tag
/// for the measurement line. Set separately from the embedded app's
/// `SHOPIFY_SCOPES` -- the two asks are different products and should
/// never be coupled.
pub fn shopify_connect_scopes() -> String {
    std::env::var("SHOPIFY_CONNECT_SCOPES")
        .unwrap_or_else(|_| "read_products,write_products,write_discounts,write_price_rules,write_script_tags".into())
}

/// `GET /connect/shopify?key=<site key>` -- the address to send the owner
/// to: Shopify's own consent screen for their shop.
pub fn handle_shopify_start(request: &Request, query: &str, db: &Db, config: &Config) -> Result<String, AppError> {
    let (site_id, _) = connectable_site(request, query, db, &config.owner_emails)?;

    // The shop has to give us its myshopify admin domain -- it is what the
    // authorize URL and every later API call hang off. The console's site
    // domain may be a custom one, which the admin API does not answer on.
    let shop = parse_query(query)
        .get("shop")
        .cloned()
        .unwrap_or_default();
    if !crate::oauth::is_valid_shop_domain(&shop) {
        return Err(AppError::BadRequest(
            "We need your Shopify admin address (it looks like your-store.myshopify.com). You'll find it in your Shopify admin, under Settings -> Domains.".into(),
        ));
    }

    let state = begin(site_id, &shop)?;
    let base = config.app_url.trim_end_matches('/');
    Ok(format!(
        "https://{shop}/admin/oauth/authorize?client_id={key}&scope={scopes}&redirect_uri={redirect}&state={state}",
        key = config.shopify_api_key,
        scopes = percent_encode(&shopify_connect_scopes()),
        redirect = crate::woo::urlencode_for_redirect(&format!("{base}/connect/shopify/callback")),
        state = state,
    ))
}

/// `GET /connect/shopify/callback` -- verify, exchange, inject, store.
pub fn handle_shopify_callback(query: &str, db: &Db, config: &Config) -> Result<String, AppError> {
    let params = parse_query(query);

    let shop = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    if !crate::oauth::is_valid_shop_domain(shop) {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }
    let state = params
        .get("state")
        .ok_or_else(|| AppError::Unauthorized("invalid or expired state".into()))?;
    // The nonce must be one we minted -- and it names the site, so this is
    // also what stops a callback being aimed at somebody else's store.
    let Some((site_id, _)) = claim(state) else {
        return Err(AppError::Unauthorized("invalid or expired state".into()));
    };
    let provided_hmac = params
        .get("hmac")
        .ok_or_else(|| AppError::Unauthorized("invalid hmac signature".into()))?;
    if !verify_callback_hmac(query, provided_hmac, &config.shopify_api_secret) {
        return Err(AppError::Unauthorized("invalid hmac signature".into()));
    }

    let code = params
        .get("code")
        .ok_or_else(|| AppError::BadRequest("missing code".into()))?;

    let http = client()?;
    let token_response = http
        .post(format!("https://{shop}/admin/oauth/access_token"))
        .json(&serde_json::json!({
            "client_id": config.shopify_api_key,
            "client_secret": config.shopify_api_secret,
            "code": code,
            // Ask for an expiring offline token explicitly. Without this
            // flag an old-style non-expiring token comes back, and the
            // Admin API refuses those outright -- the consent completes and
            // the very next read is a 403. The access token then lives a
            // day and rides on the refresh token stored beside it.
            "expiring": 1,
        }))
        .send()
        .map_err(|_| AppError::BadRequest("We couldn't reach Shopify to finish connecting.".into()))?
        .text()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let v: serde_json::Value = serde_json::from_str(&token_response)
        .map_err(|_| AppError::BadRequest("Shopify answered with something unexpected.".into()))?;
    let token = v["access_token"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest(
            "Shopify wouldn't issue the access. Did you approve the connection?".into(),
        ))?
        .to_string();
    let refresh = v["refresh_token"].as_str().unwrap_or_default().to_string();
    let expires_at = now_millis() + v["expires_in"].as_i64().unwrap_or(86_399) * 1000;

    // Prove it before keeping it -- the same read the manual path does.
    // `a` is the myshopify admin host; the token rides in `b`.
    crate::woo::keys_work_on("Shopify", shop, "", &token)?;

    // Put the line on the storefront through Shopify's own injection API.
    // Best-effort: if it fails, the owner still has the manual instructions,
    // and a failed injection must never look like a failed connection.
        let site_key = db
        .site_key_of(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .unwrap_or_default();
    inject_shopify_script(shop, &site_key, &token, config);

    // `a` carries the myshopify admin host: the site's public domain may be
    // a custom one, and the admin API only answers on myshopify.
    db.put_site_connection(site_id, "Shopify", shop, &token, Some("read_write"), now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;
    // The refresh token is the part that keeps the store usable past the
    // first day; the access token it pairs with is already in place.
    db.put_site_token(site_id, &refresh, expires_at)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    tracing::info!(shop = %shop, "shopify store connected (one click)");
    Ok(back_to_console(&config.app_url, shop))
}

fn inject_shopify_script(shop: &str, site_key: &str, token: &str, config: &Config) {
    let Ok(http) = client() else {
        tracing::warn!(shop = %shop, "script tag injection failed: no client");
        return;
    };
    // Shopify's script tag can carry a URL and nothing else -- no
    // attributes -- so the site key rides in the query string, where the
    // tracker knows to look for it.
    let src = format!(
        "{}/t.js?key={}",
        config.tracker_url.trim_end_matches('/'),
        crate::woo::urlencode_for_redirect(&site_key),
    );
    // Replace, never pile up: any tag of ours already in the theme goes
    // first, so reconnecting leaves exactly one line behind, the current one.
    if let Ok(list) = http
        .get(format!("https://{shop}/admin/api/2026-07/script_tags.json"))
        .header("X-Shopify-Access-Token", token)
        .send()
    {
        if let Ok(text) = list.text() {
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            for tag in v["script_tags"].as_array().unwrap_or(&Vec::new()) {
                let old_src = tag["src"].as_str().unwrap_or("");
                let id = tag["id"].as_i64();
                if old_src.contains("/t.js") {
                    if let Some(id) = id {
                        let _ = http
                            .delete(format!(
                                "https://{shop}/admin/api/2026-07/script_tags/{id}.json"
                            ))
                            .header("X-Shopify-Access-Token", token)
                            .send();
                    }
                }
            }
        }
    }
    match http
        .post(format!("https://{shop}/admin/api/2026-07/script_tags.json"))
        .header("X-Shopify-Access-Token", token)
        .json(&serde_json::json!({
            "script_tag": { "event": "onload", "src": src }
        }))
        .send()
    {
        Ok(r) if r.status().is_success() => {}
        Ok(r) => tracing::warn!(
            shop = %shop,
            status = %r.status(),
            "script tag could not be injected; the manual instructions still apply"
        ),
        Err(e) => tracing::warn!(shop = %shop, error = %e, "script tag injection failed"),
    }
}


// ----------------------------------------------------------------- refresh

/// Make sure a site's Shopify access token is good for a while yet,
/// refreshing it against the stored refresh token when it is close to
/// dying. A no-op for every other platform and for manual-token Shopify
/// connections, which have no refresh token to spend.
///
/// Called before the work that needs the credential -- a write that fails
/// on an expired token is a confusing way to learn about this.
pub(crate) fn ensure_fresh_shopify(db: &Db, config: &Config, site_id: i64) -> Result<(), AppError> {
    let Some((platform, a, _, _, _)) = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Ok(());
    };
    if platform != "Shopify" {
        return Ok(());
    }
    let Some((refresh_token, expires_at)) = db
        .site_token(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Ok(()); // A pasted token: it expires when its owner says so.
    };
    // Five minutes of margin: close enough to death is death, for a write.
    if expires_at - now_millis() > 5 * 60 * 1000 {
        return Ok(());
    }

    // The admin host we talked to at connect time; the site's public domain
    // as the fallback for a manual connection that never had one.
    let shop = if a.is_empty() {
        match db.site_domain_of(site_id).map_err(|e| AppError::Internal(e.to_string()))? {
            Some(domain) => domain,
            None => return Ok(()),
        }
    } else {
        a
    };

    let http = client()?;
    let response = http
        .post(format!("https://{shop}/admin/oauth/access_token"))
        .json(&serde_json::json!({
            "client_id": config.shopify_api_key,
            "client_secret": config.shopify_api_secret,
            "grant_type": "refresh_token",
            "refresh_token": refresh_token,
        }))
        .send()
        .map_err(|_| AppError::BadRequest("We couldn't reach Shopify to renew the store's access.".into()))?
        .text()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let v: serde_json::Value = serde_json::from_str(&response)
        .map_err(|_| AppError::BadRequest("Shopify answered the renewal with something unexpected.".into()))?;
    let new_token = v["access_token"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest(
            "The store's access ran out and Shopify wouldn't renew it. Connect the store again.".into(),
        ))?
        .to_string();
    let new_refresh = v["refresh_token"].as_str().unwrap_or(&refresh_token).to_string();
    let expires_at = now_millis() + v["expires_in"].as_i64().unwrap_or(86_399) * 1000;

    db.update_site_connection_secret(site_id, &new_token)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    db.put_site_token(site_id, &new_refresh, expires_at)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tracing::info!(site_id, "shopify access token refreshed");
    Ok(())
}

// --------------------------------------------------------------- BigCommerce

/// `GET /connect/bigcommerce?key=<site key>` -- the address to send the
/// owner to: BigCommerce's own install screen.
pub fn handle_bigcommerce_start(request: &Request, query: &str, db: &Db, config: &Config) -> Result<String, AppError> {
    if config.bigcommerce_client_id.is_empty() {
        return Err(AppError::BadRequest(
            "BigCommerce connection isn't switched on yet. Use the manual steps for now.".into(),
        ));
    }
    let (site_id, _) = connectable_site(request, query, db, &config.owner_emails)?;

    let state = begin(site_id, "")?;
    let base = config.app_url.trim_end_matches('/');
    Ok(format!(
        "https://login.bigcommerce.com/oauth2/authorize?client_id={key}&response_type=code&redirect_uri={redirect}&scope={scopes}&state={state}",
        key = config.bigcommerce_client_id,
        redirect = crate::woo::urlencode_for_redirect(&format!("{base}/connect/bigcommerce/callback")),
        scopes = percent_encode("store_v2_marketing store_v2_content store_v2_products_read_only"),
        state = state,
    ))
}

/// The store hash out of the `stores/abc12345` context BigCommerce passes.
fn hash_of_context(context: &str) -> &str {
    context.strip_prefix("stores/").unwrap_or(context)
}

/// `GET /connect/bigcommerce/callback` -- verify, exchange, inject, store.
pub fn handle_bigcommerce_callback(query: &str, db: &Db, config: &Config) -> Result<String, AppError> {
    let params = parse_query(query);

    let state = params
        .get("state")
        .ok_or_else(|| AppError::Unauthorized("invalid or expired state".into()))?;
    // The nonce names the site. The site's own domain comes back from
    // BigCommerce signed to the app, so the domain handed in at start is
    // not trusted here -- the one minted with the nonce is the site's
    // public address, and the hash below is the API address.
    let Some((site_id, site_domain)) = claim(state) else {
        return Err(AppError::Unauthorized("invalid or expired state".into()));
    };
    let code = params
        .get("code")
        .ok_or_else(|| AppError::BadRequest("missing code".into()))?;
    let context = params.get("context").cloned().unwrap_or_default();
    let hash = hash_of_context(&context).to_string();
    if hash.is_empty() {
        return Err(AppError::BadRequest("BigCommerce didn't say which store.".into()));
    }

    let http = client()?;
    let token_response = http
        .post("https://login.bigcommerce.com/oauth2/token")
        .json(&serde_json::json!({
            "client_id": config.bigcommerce_client_id,
            "client_secret": config.bigcommerce_client_secret,
            "code": code,
            "scope": params.get("scope").cloned().unwrap_or_default(),
            "grant_type": "authorization_code",
            "redirect_uri": format!("{}/connect/bigcommerce/callback", config.app_url.trim_end_matches('/')),
            "context": context,
        }))
        .send()
        .map_err(|_| AppError::BadRequest("We couldn't reach BigCommerce to finish connecting.".into()))?
        .text()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let v: serde_json::Value = serde_json::from_str(&token_response)
        .map_err(|_| AppError::BadRequest("BigCommerce answered with something unexpected.".into()))?;
    let token = v["access_token"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest(
            "BigCommerce wouldn't issue the access. Did you click Install?".into(),
        ))?
        .to_string();

    // Prove it before keeping it. `a` is the store hash, `b` the token.
    crate::woo::keys_work_on("BigCommerce", &hash, &hash, &token)?;

    // The line on the storefront, through BigCommerce's Script Manager API.
    let site_key = db
        .site_key_of(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .unwrap_or_default();
    inject_bigcommerce_script(&hash, &site_key, &token, config);

    db.put_site_connection(site_id, "BigCommerce", &hash, &token, Some("read_write"), now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;

    tracing::info!(hash = %hash, "bigcommerce store connected (one click)");
    Ok(back_to_console(&config.app_url, &site_domain))
}

fn inject_bigcommerce_script(hash: &str, site_key: &str, token: &str, config: &Config) {
    let Ok(http) = client() else {
        tracing::warn!(hash = %hash, "script injection failed: no client");
        return;
    };
    let src = format!(
        "{}/t.js?key={}",
        config.tracker_url.trim_end_matches('/'),
        crate::woo::urlencode_for_redirect(site_key),
    );
    match http
        .post(format!("https://api.bigcommerce.com/stores/{hash}/v3/content/scripts"))
        .header("X-Auth-Token", token)
        .json(&serde_json::json!({
            "name": "GaugeData",
            "description": "GaugeData live store measurement",
            "src": src,
            "auto_uninstall": true,
            "load_method": "default",
            "location": "head",
            "visibility": "all_pages",
            "kind": "script_tag",
            "consent": "none"
        }))
        .send()
    {
        Ok(r) if r.status().is_success() => {}
        Ok(r) => tracing::warn!(
            hash = %hash,
            status = %r.status(),
            "storefront script could not be injected; the manual instructions still apply"
        ),
        Err(e) => tracing::warn!(hash = %hash, error = %e, "script injection failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_good_once_and_names_its_site() {
        let id = begin(7, "shop.test").expect("begin");
        assert_eq!(claim(&id), Some((7, "shop.test".to_string())));
        assert_eq!(claim(&id), None, "replayed");
    }

    #[test]
    fn an_expired_state_is_not_claimable() {
        handshakes()
            .lock()
            .unwrap()
            .insert("stale".into(), (9, "shop.test".into(), now_millis() - 1));
        assert_eq!(claim("stale"), None);
    }

    #[test]
    fn the_context_hash_strips_the_prefix_and_survives_without_it() {
        assert_eq!(hash_of_context("stores/abc12345"), "abc12345");
        assert_eq!(hash_of_context("abc12345"), "abc12345");
    }

    #[test]
    fn the_console_landing_names_the_site_and_the_connection() {
        let url = back_to_console("https://api.test/", "shop.test");
        assert!(url.starts_with("https://api.test/app?site=shop.test"), "{url}");
        assert!(url.contains("connected=1"), "{url}");
    }

    #[test]
    fn scopes_encode_without_touching_their_names() {
        assert_eq!(
            percent_encode("a_b,c d"),
            "a_b,c%20d",
            "only the space is an encoding problem"
        );
    }
}
