use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::config::Config;
use crate::errors::AppError;

type HmacSha256 = Hmac<Sha256>;

/// The claims this app actually needs out of a Shopify-issued App Bridge
/// session token (a JWT). Shopify's tokens carry more fields (iss, sub,
/// sid, nbf...) but `dest` (the shop) and `exp` are all the daemon needs to
/// decide "which shop, and is this still valid".
#[derive(Debug, serde::Deserialize)]
struct SessionTokenPayload {
    dest: String,
    aud: String,
    exp: i64,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_secs() as i64
}

/// Verifies an App Bridge session token (JWT, HS256-signed with the app's
/// client secret) and returns the shop domain it was issued for.
///
/// Session tokens are short-lived (~1 minute) by design -- callers should
/// not cache the *verification result* beyond that window, though the
/// frontend caching the raw token string for its validity window (rather
/// than fetching a fresh one per request) is expected and fine.
pub fn verify_session_token(token: &str, config: &Config) -> Result<String, AppError> {
    let mut parts = token.split('.');
    let header_b64 = parts
        .next()
        .ok_or_else(|| AppError::Unauthorized("malformed session token".into()))?;
    let payload_b64 = parts
        .next()
        .ok_or_else(|| AppError::Unauthorized("malformed session token".into()))?;
    let signature_b64 = parts
        .next()
        .ok_or_else(|| AppError::Unauthorized("malformed session token".into()))?;
    if parts.next().is_some() {
        return Err(AppError::Unauthorized("malformed session token".into()));
    }

    let signing_input = format!("{header_b64}.{payload_b64}");
    let signature = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(signature_b64)
        .map_err(|_| AppError::Unauthorized("malformed session token signature".into()))?;

    let mut mac = HmacSha256::new_from_slice(config.shopify_api_secret.as_bytes())
        .map_err(|_| AppError::Internal("invalid HMAC key length".into()))?;
    mac.update(signing_input.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| AppError::Unauthorized("invalid session token signature".into()))?;

    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| AppError::Unauthorized("malformed session token payload".into()))?;
    let claims: SessionTokenPayload = serde_json::from_slice(&payload_bytes)
        .map_err(|_| AppError::Unauthorized("malformed session token claims".into()))?;

    if claims.aud != config.shopify_api_key {
        return Err(AppError::Unauthorized(
            "session token issued for a different app".into(),
        ));
    }
    // App Bridge session tokens live only ~60s. Allow a small grace window
    // for clock skew between the merchant's browser and this host, and for
    // a token that was cached client-side right up to its expiry — without
    // it the dashboard logs a steady trickle of harmless "expired" 401s.
    const CLOCK_SKEW_LEEWAY_SECS: i64 = 30;
    if claims.exp + CLOCK_SKEW_LEEWAY_SECS <= now_secs() {
        return Err(AppError::Unauthorized("session token expired".into()));
    }

    let shop_domain = claims
        .dest
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    Ok(shop_domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(header_b64: &str, payload_b64: &str, secret: &str) -> String {
        let signing_input = format!("{header_b64}.{payload_b64}");
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(signing_input.as_bytes());
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    fn make_token(dest: &str, aud: &str, exp: i64, secret: &str) -> String {
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload_json = serde_json::json!({ "dest": dest, "aud": aud, "exp": exp }).to_string();
        let payload =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload_json.as_bytes());
        let signature = sign(&header, &payload, secret);
        format!("{header}.{payload}.{signature}")
    }

    fn test_config(secret: &str, api_key: &str) -> Config {
        Config {
            port: 8080,
            db_path: ":memory:".to_string(),
            shopify_api_key: api_key.to_string(),
            shopify_api_secret: secret.to_string(),
            app_url: "http://localhost:8080".to_string(),
            dashboard_url: "http://localhost:5173".to_string(),
            tracker_url: "http://localhost:8080".to_string(),
            scopes: "read_orders".to_string(),
            bigcommerce_client_id: String::new(),
            bigcommerce_client_secret: String::new(),
            resend_api_key: String::new(),
            mail_from: String::new(),
            billing_test_mode: true,
            stripe_secret: String::new(),
            stripe_webhook_secret: String::new(),
            stripe_price_id: String::new(),
            stripe_price_many: String::new(),
            stripe_price_agency: String::new(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            marketing_url: "https://gaugedata.pro".to_string(),
            trial_days: 3,
            owner_emails: Vec::new(),
            owner_password: String::new(),
            demo_connect: false,
            ai_base_url: String::new(),
            ai_api_key: String::new(),
            ai_model: String::new(),
            admin_token: None,
            product: crate::product::Product::Both,
        }
    }

    #[test]
    fn valid_token_yields_shop_domain() {
        let config = test_config("secret", "api-key-1");
        // Real Shopify session tokens carry `dest` as just the shop's origin
        // (no path), e.g. "https://shop-a.myshopify.com".
        let token = make_token(
            "https://shop-a.myshopify.com",
            "api-key-1",
            now_secs() + 60,
            "secret",
        );
        assert_eq!(
            verify_session_token(&token, &config).unwrap(),
            "shop-a.myshopify.com"
        );
    }

    #[test]
    fn trailing_slash_in_dest_is_stripped() {
        let config = test_config("secret", "api-key-1");
        let token = make_token(
            "https://shop-a.myshopify.com/",
            "api-key-1",
            now_secs() + 60,
            "secret",
        );
        assert_eq!(
            verify_session_token(&token, &config).unwrap(),
            "shop-a.myshopify.com"
        );
    }

    #[test]
    fn wrong_signature_is_rejected() {
        let config = test_config("secret", "api-key-1");
        let token = make_token(
            "https://shop-a.myshopify.com",
            "api-key-1",
            now_secs() + 60,
            "wrong-secret",
        );
        assert!(verify_session_token(&token, &config).is_err());
    }

    #[test]
    fn wrong_audience_is_rejected() {
        let config = test_config("secret", "api-key-1");
        let token = make_token(
            "https://shop-a.myshopify.com",
            "some-other-app",
            now_secs() + 60,
            "secret",
        );
        assert!(verify_session_token(&token, &config).is_err());
    }

    #[test]
    fn expired_token_is_rejected() {
        let config = test_config("secret", "api-key-1");
        let token = make_token(
            "https://shop-a.myshopify.com",
            "api-key-1",
            now_secs() - 60,
            "secret",
        );
        assert!(verify_session_token(&token, &config).is_err());
    }

    #[test]
    fn malformed_token_is_rejected() {
        let config = test_config("secret", "api-key-1");
        assert!(verify_session_token("not-a-jwt", &config).is_err());
    }
}
