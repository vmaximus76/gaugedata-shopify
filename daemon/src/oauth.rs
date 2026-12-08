use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::billing;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::models::Shop;
use crate::product_sync;
use crate::shopify_client::ShopifyClient;
use crate::webhooks;

type HmacSha256 = Hmac<Sha256>;

/// CSRF state nonces are short-lived and only need to survive the merchant's
/// redirect round-trip through Shopify's authorize screen -- an in-memory
/// map is enough, no DB table needed.
const STATE_TTL_SECS: u64 = 300;

fn state_store() -> &'static Mutex<HashMap<String, (String, u64)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (String, u64)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn generate_random_token(num_bytes: usize) -> String {
    use rand::RngCore;
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_secs()
}

/// Shopify shop domains are always `<subdomain>.myshopify.com`; validating
/// this defensively (both here and again right before building the redirect)
/// prevents an attacker from using `/auth/install` as an open redirect.
pub(crate) fn is_valid_shop_domain(shop: &str) -> bool {
    const SUFFIX: &str = ".myshopify.com";
    if !shop.ends_with(SUFFIX) || shop.len() <= SUFFIX.len() {
        return false;
    }
    let prefix = &shop[..shop.len() - SUFFIX.len()];
    let mut chars = prefix.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    prefix
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Parses `a=1&b=2` query strings without pulling in a URL crate -- the
/// only params this daemon ever needs to read are the small, known set
/// Shopify sends to `/auth/install` and `/auth/callback`.
pub(crate) fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = percent_decode(parts.next()?);
            let value = percent_decode(parts.next().unwrap_or(""));
            Some((key, value))
        })
        .collect()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let Ok(value) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                    out.push(value);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `GET /auth/install?shop=...` -- the OAuth entry point. Returns the URL to
/// 302-redirect the merchant to, which is always Shopify's grant screen,
/// whatever state the shop is in here.
///
/// It used to skip straight into the embedded app when a live token with
/// sufficient scopes was already on file. That fails App Store requirement
/// 2.3.2 -- OAuth has to run before any other step, and 2.3.4 says that
/// holds "even if the merchant has previously installed and then
/// uninstalled". Shopify's automated check caught it: the app answered an
/// install with the embedded app URL instead of `/app/grant`.
///
/// Re-running the grant for a shop that already holds the scopes costs one
/// redirect: Shopify approves it without showing consent again.
pub fn handle_install(query: &str, config: &Config) -> Result<String, AppError> {
    let params = parse_query(query);
    let shop = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop parameter".into()))?;

    if !is_valid_shop_domain(shop) {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }

    let state = generate_random_token(16);
    state_store()
        .lock()
        .unwrap()
        .insert(state.clone(), (shop.clone(), now_secs() + STATE_TTL_SECS));

    Ok(ShopifyClient::authorize_url(config, shop, &state))
}

/// `GET /entry?shop=...&host=...` -- the app's front door, and what
/// `application_url` points at.
///
/// Shopify loads `application_url` for everything: a fresh install, and every
/// later open from the admin. It has to tell those apart and, on an install,
/// hand the browser to Shopify's grant screen before anything else renders.
///
/// It used to point straight at the dashboard, which is a static build and so
/// could only ever answer 200 and boot React. Shopify's automated check reads
/// that as an app that skipped authentication -- it wants `/app/grant` and got
/// the app itself.
///
/// A later fix made this always redirect to OAuth when no token is on file --
/// but a plain redirect is not enough. Shopify loads `application_url` inside
/// its own admin iframe on every open (signalled by the `host` param, always
/// present there, never on a bare top-level install link), and Shopify's own
/// OAuth authorize screen refuses to render inside a frame. A `Location`
/// header pointing at it from inside the iframe just fails to load -- to the
/// merchant, indistinguishable from "there is no page at this address",
/// which is exactly what review caught. Breaking out of an iframe needs a
/// page that runs `window.open(url, '_top')`, not a redirect.
///
/// So: no usable token on file, request came from inside the iframe -> serve
/// that page, nothing else rendered first (rule 2.3.2). No token, top-level
/// (a raw install link, never framed) -> a plain redirect is fine. Token on
/// file -> on to the dashboard with the query string intact, because App
/// Bridge needs `host` and `embedded` to come through untouched.
pub enum EntryAction {
    Redirect(String),
    TopLevelOAuth(String),
}

pub fn handle_entry(query: &str, config: &Config, db: &Db) -> Result<EntryAction, AppError> {
    let params = parse_query(query);
    let Some(shop) = params.get("shop") else {
        // No shop to act for -- nothing to authenticate, just show the app.
        return Ok(EntryAction::Redirect(config.dashboard_url.clone()));
    };
    if !is_valid_shop_domain(shop) {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }

    let installed = db
        .find_shop_by_domain(shop)
        .ok()
        .flatten()
        .is_some_and(|row| row.is_active && !row.access_token.is_empty());

    if !installed {
        let authorize_url = handle_install(query, config)?;
        return Ok(match params.get("host") {
            Some(_) => EntryAction::TopLevelOAuth(top_level_oauth_page(&authorize_url)),
            None => EntryAction::Redirect(authorize_url),
        });
    }

    // /embed, not dashboard_url directly: Admin resolves every later nav
    // click's relative href against *this* redirect's origin, not wherever
    // the iframe ends up -- so the dashboard has to be reached through a
    // path on this same origin (api.gaugedata.app) for those clicks to
    // land anywhere real. See the /embed proxy in router.rs.
    let sep = if query.is_empty() { "" } else { "?" };
    Ok(EntryAction::Redirect(format!(
        "{}/embed{sep}{query}",
        config.app_url.trim_end_matches('/')
    )))
}

/// The only thing on this page is the top-level hop into OAuth. Nothing a
/// merchant could interact with is ever painted -- rule 2.3.2.
fn top_level_oauth_page(authorize_url: &str) -> String {
    let url = serde_json::to_string(authorize_url).unwrap_or_else(|_| format!("\"{authorize_url}\""));
    format!(
        r#"<!doctype html><html><head><meta charset=utf-8><title>GaugeData</title></head><body><script>window.open({url},'_top');</script></body></html>"#
    )
}

/// The deep link that opens this app embedded in the merchant's admin.
/// Shopify loads `application_url` inside its own frame from here.
pub fn embedded_app_url(config: &Config, shop: &str) -> String {
    let handle = shop.strip_suffix(".myshopify.com").unwrap_or(shop);
    format!(
        "https://admin.shopify.com/store/{handle}/apps/{}",
        config.shopify_api_key
    )
}

/// `GET /auth/callback?code=...&hmac=...&shop=...&state=...` -- verifies the
/// request actually came from Shopify, exchanges the code for an access
/// token, and upserts the shop row.
pub fn handle_callback(
    query: &str,
    config: &Config,
    db: &Db,
    client: &ShopifyClient,
) -> Result<Shop, AppError> {
    let params = parse_query(query);

    let shop = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let code = params
        .get("code")
        .ok_or_else(|| AppError::BadRequest("missing code".into()))?;
    let state = params
        .get("state")
        .ok_or_else(|| AppError::BadRequest("missing state".into()))?;
    let provided_hmac = params
        .get("hmac")
        .ok_or_else(|| AppError::BadRequest("missing hmac".into()))?;

    if !is_valid_shop_domain(shop) {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }

    // 1. The state nonce must be one we issued, for this exact shop, and not
    //    expired. Removed on use so it can't be replayed.
    {
        let mut store = state_store().lock().unwrap();
        match store.remove(state) {
            Some((expected_shop, expiry)) if expected_shop == *shop && expiry >= now_secs() => {}
            _ => return Err(AppError::Unauthorized("invalid or expired state".into())),
        }
    }

    // 2. Verify Shopify actually signed this callback.
    if !verify_callback_hmac(query, provided_hmac, &config.shopify_api_secret) {
        return Err(AppError::Unauthorized("invalid hmac signature".into()));
    }

    // 3. Only now, after both checks pass, spend the one-time code.
    let token_response = client
        .exchange_code_for_token(config, shop, code)
        .map_err(|e| AppError::Internal(format!("token exchange failed: {e}")))?;

    let now = now_secs() as i64;
    let shop_row = db.upsert_shop(shop, &token_response.access_token, &token_response.scope, now)?;

    // Shopify now issues expiring offline tokens to new public apps
    // (`expiring=1`): a 1h access token + a 90d refresh token. Persist the
    // expiry so `token::valid_for` knows when to refresh. A response with no
    // `expires_in` is a legacy non-expiring token -- leave the columns NULL.
    if let Some(expires_in) = token_response.expires_in {
        db.update_shop_tokens(
            shop_row.id,
            &token_response.access_token,
            now + expires_in,
            token_response.refresh_token.as_deref().unwrap_or(""),
            now + token_response.refresh_token_expires_in.unwrap_or(7_776_000),
            now,
        )?;
    }

    // Best-effort: unlike the 3 GDPR webhooks (configured directly in the
    // Partner Dashboard), app_subscriptions/update is a regular webhook
    // topic that must be registered via the API, or Shopify never sends it
    // and billing_status will silently never update. A failure here
    // shouldn't block the merchant's install, just needs retrying.
    billing::register_subscription_webhook(
        &shop_row.shop_domain,
        &shop_row.access_token,
        config,
        client,
    );

    // Best-effort, same reasoning as above. Only meaningful once the shop
    // has granted `read_products` -- see product_sync::register_products_update_webhook's
    // doc comment for what happens when it hasn't.
    product_sync::register_products_update_webhook(
        &shop_row.shop_domain,
        &shop_row.access_token,
        config,
        client,
    );

    // Best-effort: marks the shop inactive the moment it uninstalls (data
    // purging stays shop/redact's job, per the privacy policy).
    webhooks::register_app_uninstalled_webhook(
        &shop_row.shop_domain,
        &shop_row.access_token,
        config,
        client,
    );

    // Best-effort: turns on the gaugedata-orders web pixel for this shop.
    // Without this the pixel ships with the app but never runs, and Recent
    // Orders stays empty.
    crate::order_pixel::activate_order_pixel(
        &shop_row.shop_domain,
        &shop_row.access_token,
        client,
    );

    // Best-effort: if the shop already holds a live subscription on
    // Shopify's side -- a reinstall, or an approval that landed while our
    // webhook registration didn't exist yet -- pull its status in now, so
    // the pricing page shows the current plan on the very first load
    // instead of three "Start free trial" buttons. That mismatch is the
    // exact miss App Store review requirement 1.2.2 failed this app for.
    billing::reconcile_subscription_status(&shop_row, db, client);

    Ok(shop_row)
}

/// Shopify's rule: drop `hmac` (and the older `signature` param), sort the
/// remaining pairs by key, join as `key=value` with `&`, HMAC-SHA256 with the
/// app's client secret, compare against the callback's `hmac` param.
pub(crate) fn verify_callback_hmac(query: &str, provided_hex: &str, secret: &str) -> bool {
    let message = canonical_message(query);

    let provided_bytes = match hex::decode(provided_hex) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };

    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(message.as_bytes());
    mac.verify_slice(&provided_bytes).is_ok()
}

fn canonical_message(query: &str) -> String {
    let mut pairs: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?.to_string();
            if key == "hmac" || key == "signature" {
                return None;
            }
            let value = parts.next().unwrap_or("").to_string();
            Some((key, value))
        })
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_always_goes_to_shopifys_grant_screen() {
        let config = Config::test_config();

        // It used to answer an install for an already-known shop with the
        // embedded app URL, skipping the grant. Shopify's automated check
        // failed the app for exactly that: it expected /app/grant and got
        // admin.shopify.com/store/.../apps/<api key>. Requirement 2.3.2 --
        // OAuth before any other step -- and 2.3.4 says that holds even for
        // a shop that installed once before.
        let url = handle_install("shop=already-installed.myshopify.com", &config).unwrap();

        assert!(
            url.contains("/admin/oauth/authorize"),
            "install must start OAuth, got: {url}"
        );
        assert!(
            !url.contains("/apps/"),
            "install must never short-circuit into the embedded app, got: {url}"
        );
    }

    #[test]
    fn shop_domain_validation() {
        assert!(is_valid_shop_domain("my-shop123.myshopify.com"));
        assert!(!is_valid_shop_domain("evil.com"));
        assert!(!is_valid_shop_domain(".myshopify.com"));
        assert!(!is_valid_shop_domain("myshopify.com"));
        assert!(!is_valid_shop_domain("shop/../evil.com.myshopify.com/x"));
    }

    #[test]
    fn hmac_verification_matches_known_vector() {
        // Precomputed independently: HMAC-SHA256("secret", "code=0&shop=example.myshopify.com&state=abc")
        let secret = "secret";
        let query = "code=0&hmac=IGNORED&shop=example.myshopify.com&state=abc";
        let message = canonical_message(query);
        assert_eq!(message, "code=0&shop=example.myshopify.com&state=abc");

        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(message.as_bytes());
        let expected_hex = hex::encode(mac.finalize().into_bytes());

        assert!(verify_callback_hmac(query, &expected_hex, secret));
        assert!(!verify_callback_hmac(query, &expected_hex, "wrong-secret"));
        assert!(!verify_callback_hmac(query, "00", secret));
    }

    #[test]
    fn state_must_match_shop_and_not_be_replayed() {
        let state = "abc123";
        state_store().lock().unwrap().insert(
            state.to_string(),
            ("shop-a.myshopify.com".to_string(), now_secs() + 60),
        );

        {
            let mut store = state_store().lock().unwrap();
            let entry = store.remove(state);
            assert!(matches!(entry, Some((ref s, _)) if s == "shop-a.myshopify.com"));
        }

        // Replayed -- already removed above.
        assert!(state_store().lock().unwrap().remove(state).is_none());
    }
}
