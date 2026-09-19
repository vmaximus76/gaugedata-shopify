//! IndexNow: tells Bing, Yandex, and the other participating engines the
//! instant a product changes, instead of waiting for them to get around to
//! recrawling. Google never joined IndexNow, so this deliberately doesn't
//! claim to reach Google -- see product_sync.rs's webhook handler for the
//! honest split of what actually happens where.
//!
//! Ownership proof works by having the shop's own domain serve back a key
//! IndexNow gave us. GaugeData doesn't control any merchant's domain, so
//! that key is served through Shopify's app proxy (`/apps/gaugedata/*`,
//! configured in shopify.app.toml), which Shopify forwards to this daemon
//! while making it appear to come from the merchant's own domain -- the
//! same-origin proof IndexNow requires.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;

type HmacSha256 = Hmac<Sha256>;

const INDEXNOW_ENDPOINT: &str = "https://api.indexnow.org/indexnow";

/// Shopify's app proxy signature: every forwarded query param except
/// `signature` itself, sorted by key, joined as `key=value` with no
/// separator between pairs, HMAC-SHA256'd with the app's client secret,
/// hex-encoded. Confirms the request actually came from Shopify's proxy
/// and wasn't hand-crafted to fetch someone else's key file.
fn verify_app_proxy_signature(query: &str, secret: &str) -> bool {
    let mut provided = None;
    let mut pairs: Vec<(String, String)> = Vec::new();

    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |s: &str| -> String {
            urlencoding_decode(s)
        };
        if k == "signature" {
            provided = Some(decode(v));
        } else {
            pairs.push((decode(k), decode(v)));
        }
    }
    let Some(provided) = provided else { return false };

    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let message: String = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("");

    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(message.as_bytes());
    let expected = hex::encode(mac.finalize().into_bytes());
    expected == provided
}

/// Minimal `application/x-www-form-urlencoded`-style decoder -- avoids
/// pulling in a URL crate for the one thing this file needs from it.
fn urlencoding_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let Ok(byte) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(byte as char);
                    i += 3;
                    continue;
                }
                out.push('%');
                i += 1;
            }
            b'+' => {
                out.push(' ');
                i += 1;
            }
            b => {
                out.push(b as char);
                i += 1;
            }
        }
    }
    out
}

/// `GET /proxy/<key>.txt` -- the app-proxy-forwarded request for IndexNow's
/// ownership key file. Only ever serves the exact key already on file for
/// the shop identified in the (verified) proxy request; a mismatched or
/// unverified request 404s rather than leaking anything about whether a
/// key exists.
pub fn handle_proxy_key_file(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    if !verify_app_proxy_signature(query, &config.shopify_api_secret) {
        return Err(AppError::NotFound);
    }

    let params = crate::oauth::parse_query(query);
    let shop_domain = params.get("shop").ok_or(AppError::NotFound)?;
    let requested_key = request
        .url()
        .split_once('?')
        .map(|(path, _)| path)
        .unwrap_or(request.url())
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim_end_matches(".txt");

    let shop = db
        .find_shop_by_domain(shop_domain)?
        .filter(|s| s.is_active)
        .ok_or(AppError::NotFound)?;
    let real_key = db.get_or_create_indexnow_key(shop.id)?;

    if requested_key != real_key {
        return Err(AppError::NotFound);
    }
    Ok(real_key.into_bytes())
}

/// Submits one URL to IndexNow. Best-effort and silent on failure by
/// design (same posture as the rest of the products/update path) -- a
/// missed notification just means that engine finds the change on its own
/// next crawl instead of instantly, not a broken product sync.
pub fn submit_url(db: &Db, shop_id: i64, shop_domain: &str, product_path: &str) {
    let key = match db.get_or_create_indexnow_key(shop_id) {
        Ok(k) => k,
        Err(e) => {
            tracing::warn!(error = %e, %shop_domain, "indexnow: could not load/create key");
            return;
        }
    };

    let url = format!("https://{shop_domain}{product_path}");
    let key_location = format!("https://{shop_domain}/apps/gaugedata/{key}.txt");

    let body = serde_json::json!({
        "host": shop_domain,
        "key": key,
        "keyLocation": key_location,
        "urlList": [url],
    });

    let client = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    match client.post(INDEXNOW_ENDPOINT).json(&body).send() {
        Ok(resp) if resp.status().is_success() => {
            tracing::info!(%shop_domain, %product_path, "indexnow: submitted");
        }
        Ok(resp) => {
            // Best-effort by contract: a rejected ping just means that
            // engine finds the change on its next crawl. Not a warning.
            tracing::debug!(%shop_domain, status = %resp.status(), "indexnow: submission rejected");
        }
        Err(e) => {
            tracing::debug!(error = %e, %shop_domain, "indexnow: request failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_matches_known_vector() {
        let secret = "shhh";
        // Two params, sorted: path_prefix, shop -- concatenated with no separator.
        let message = "path_prefix=/apps/gaugedatashop=test.myshopify.com";
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(message.as_bytes());
        let sig = hex::encode(mac.finalize().into_bytes());

        let query = format!("shop=test.myshopify.com&path_prefix=%2Fapps%2Fgaugedata&signature={sig}");
        assert!(verify_app_proxy_signature(&query, secret));
        assert!(!verify_app_proxy_signature(&query, "wrong-secret"));
    }

    #[test]
    fn missing_signature_fails_closed() {
        assert!(!verify_app_proxy_signature("shop=test.myshopify.com", "any-secret"));
    }

    #[test]
    fn url_decoding_handles_percent_and_plus() {
        assert_eq!(urlencoding_decode("%2Fapps%2Fgaugedata"), "/apps/gaugedata");
        assert_eq!(urlencoding_decode("a+b"), "a b");
    }
}
