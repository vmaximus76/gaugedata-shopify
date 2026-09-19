use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;

type HmacSha256 = Hmac<Sha256>;

/// The three GDPR-mandatory webhook topics every Shopify app must implement.
pub const CUSTOMERS_DATA_REQUEST: &str = "customers/data_request";
pub const CUSTOMERS_REDACT: &str = "customers/redact";
pub const SHOP_REDACT: &str = "shop/redact";

/// Marks the shop inactive on uninstall. Distinct from `shop/redact` (which
/// Shopify fires ~48h later and which purges all data): this one only stops
/// serving the shop, matching the privacy policy's two-step story.
pub const APP_UNINSTALLED: &str = "app/uninstalled";

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_millis() as i64
}

/// Verifies `X-Shopify-Hmac-Sha256` against the **raw** request body bytes.
/// Must run before any JSON parsing -- parsing can reorder keys or normalize
/// whitespace, which would break the signature check even for a genuine
/// Shopify request.
fn verify_webhook_hmac(raw_body: &[u8], provided_base64: &str, secret: &str) -> bool {
    let provided_bytes = match base64::engine::general_purpose::STANDARD.decode(provided_base64) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };

    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(raw_body);
    mac.verify_slice(&provided_bytes).is_ok()
}

/// The actual per-topic side effect, once the delivery is verified and known
/// to be fresh (not a Shopify redelivery of something already processed).
/// Pulled out as a function of plain values (no `Request`) so it's directly
/// unit-testable against an in-memory `Db`.
fn apply_topic(db: &Db, shop_domain: &str, topic: &str) -> Result<(), AppError> {
    match topic {
        CUSTOMERS_DATA_REQUEST | CUSTOMERS_REDACT => {
            // This app stores no customer-level PII -- only opaque event
            // payloads keyed by shop, never by customer. Acknowledging and
            // logging the request *is* the complete, correct action; there
            // is no customer-scoped data to look up or erase.
            tracing::info!(%shop_domain, %topic, "GDPR customer webhook acknowledged (no customer-level data stored)");
            Ok(())
        }
        SHOP_REDACT => {
            let deleted = db.delete_shop_by_domain(shop_domain)?;
            tracing::info!(%shop_domain, deleted, "shop/redact: purged shop row (events cascade-deleted)");
            Ok(())
        }
        APP_UNINSTALLED => {
            let now_secs = now_millis() / 1000;
            let rows = db.mark_shop_uninstalled(shop_domain, now_secs)?;
            tracing::info!(%shop_domain, rows, "app/uninstalled: shop marked inactive (data purge deferred to shop/redact)");
            Ok(())
        }
        _ => Err(AppError::NotFound),
    }
}

/// Records the delivery (or recognizes it as a duplicate), and only on a
/// fresh delivery actually applies the topic's side effect and marks it
/// processed. Idempotent: Shopify may redeliver the same `shopify_webhook_id`
/// and a repeat delivery must be a safe no-op, not re-run the redact logic.
fn process_webhook(
    db: &Db,
    webhook_id: &str,
    shop_domain: &str,
    topic: &str,
    payload_json: &str,
) -> Result<(), AppError> {
    let now = now_millis();
    let is_fresh = db.record_webhook_received(webhook_id, shop_domain, topic, payload_json, now)?;
    if !is_fresh {
        tracing::info!(%webhook_id, %topic, "duplicate webhook delivery, acknowledging without reprocessing");
        return Ok(());
    }

    apply_topic(db, shop_domain, topic)?;
    db.mark_webhook_processed(webhook_id, now)?;
    Ok(())
}

fn header_value(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.to_string())
}

/// A webhook delivery whose signature has already been verified -- the
/// common prefix every Shopify webhook handler needs (GDPR topics here,
/// `app_subscriptions/update` in `billing.rs`), factored out so both share
/// one HMAC-verification code path rather than two.
pub(crate) struct VerifiedWebhook {
    pub shop_domain: String,
    pub webhook_id: String,
    pub raw_body: Vec<u8>,
}

pub(crate) fn verify_and_extract(
    request: &mut Request,
    config: &Config,
) -> Result<VerifiedWebhook, AppError> {
    let provided_hmac = header_value(request, "X-Shopify-Hmac-Sha256")
        .ok_or_else(|| AppError::Unauthorized("missing hmac header".into()))?;
    let shop_domain = header_value(request, "X-Shopify-Shop-Domain")
        .ok_or_else(|| AppError::BadRequest("missing shop domain header".into()))?;
    // `X-Shopify-Webhook-Id` is only ever a deduplication key, so a delivery
    // without one is still a perfectly good webhook and must not be turned
    // away -- rejecting those failed Shopify's compliance check, which signs
    // its probe correctly but doesn't send the header.
    //
    // The HMAC stands in when it's absent: it's derived from the body and our
    // secret, so a redelivery of the same payload hashes the same and is still
    // caught as a duplicate.
    let webhook_id = header_value(request, "X-Shopify-Webhook-Id")
        .unwrap_or_else(|| provided_hmac.clone());

    let mut raw_body = Vec::new();
    request
        .as_reader()
        .read_to_end(&mut raw_body)
        .map_err(|e| AppError::Internal(format!("failed to read webhook body: {e}")))?;

    if !verify_webhook_hmac(&raw_body, &provided_hmac, &config.shopify_api_secret) {
        return Err(AppError::Unauthorized("invalid webhook hmac".into()));
    }

    Ok(VerifiedWebhook {
        shop_domain,
        webhook_id,
        raw_body,
    })
}

/// Registers `app/uninstalled` for this shop, mirroring the best-effort
/// registration pattern in billing.rs/product_sync.rs. Fires at install time
/// so an uninstall is noticed the moment it happens.
pub fn register_app_uninstalled_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) {
    if let Err(e) = try_register_app_uninstalled_webhook(shop_domain, access_token, config, client)
    {
        tracing::warn!(%shop_domain, error = %e, "failed to register app/uninstalled webhook");
    }
}

fn try_register_app_uninstalled_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) -> Result<(), AppError> {
    const MUTATION: &str = r#"
        mutation RegisterAppUninstalledWebhook($topic: WebhookSubscriptionTopic!, $webhookSubscription: WebhookSubscriptionInput!) {
          webhookSubscriptionCreate(topic: $topic, webhookSubscription: $webhookSubscription) {
            webhookSubscription { id }
            userErrors { field message }
          }
        }
    "#;

    let callback_url = format!("{}/webhooks/app/uninstalled", config.app_url);
    let variables = serde_json::json!({
        "topic": "APP_UNINSTALLED",
        "webhookSubscription": { "callbackUrl": callback_url, "format": "JSON" }
    });

    let response = client
        .graphql(shop_domain, access_token, MUTATION, variables)
        .map_err(|e| {
            AppError::Internal(format!("webhook registration GraphQL call failed: {e}"))
        })?;

    let user_errors = response["data"]["webhookSubscriptionCreate"]["userErrors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "Shopify webhook registration error: {user_errors:?}"
        )));
    }

    Ok(())
}

/// Entry point wired from `router.rs` for each of the three GDPR webhook
/// routes, with `topic` fixed per-route (not read from a header) since each
/// is its own path.
/// `POST /webhooks/compliance` -- one endpoint for all three mandatory
/// compliance topics, which is the shape Shopify's TOML actually configures:
/// a single `[[webhooks.subscriptions]]` block listing `compliance_topics`
/// against one `uri`.
///
/// The topic arrives in `X-Shopify-Topic`. Anything unrecognised is still
/// acknowledged rather than refused -- the signature has already been checked
/// by the time we get here, so it genuinely came from Shopify, and arguing
/// with it only earns a retry.
pub fn handle_compliance_webhook(
    request: &mut Request,
    config: &Config,
    db: &Db,
) -> Result<Vec<u8>, AppError> {
    let topic = header_value(request, "X-Shopify-Topic").unwrap_or_default();
    let topic = match topic.as_str() {
        CUSTOMERS_DATA_REQUEST => CUSTOMERS_DATA_REQUEST,
        CUSTOMERS_REDACT => CUSTOMERS_REDACT,
        SHOP_REDACT => SHOP_REDACT,
        other => {
            tracing::warn!(topic = %other, "compliance endpoint got an unexpected topic");
            CUSTOMERS_DATA_REQUEST
        }
    };
    handle_webhook_request(request, topic, config, db)
}

pub fn handle_webhook_request(
    request: &mut Request,
    topic: &str,
    config: &Config,
    db: &Db,
) -> Result<Vec<u8>, AppError> {
    let verified = verify_and_extract(request, config)?;
    let payload_json = String::from_utf8_lossy(&verified.raw_body).into_owned();
    process_webhook(
        db,
        &verified.webhook_id,
        &verified.shop_domain,
        topic,
        &payload_json,
    )?;

    Ok(b"OK".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn hmac_verification_matches_known_vector() {
        let secret = "shhh";
        let body = br#"{"shop_id":123,"shop_domain":"example.myshopify.com"}"#;

        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        let expected_b64 =
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());

        assert!(verify_webhook_hmac(body, &expected_b64, secret));
        assert!(!verify_webhook_hmac(body, &expected_b64, "wrong-secret"));
        assert!(!verify_webhook_hmac(body, "not-valid-base64!!", secret));
    }

    #[test]
    fn shop_redact_deletes_shop_and_cascades_events() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("redact-me.myshopify.com", "tok", "read_orders", 1)
            .unwrap();
        db.insert_event(shop.id, &[9u8; 40], true, 10).unwrap();

        process_webhook(&db, "wh-1", &shop.shop_domain, SHOP_REDACT, "{}").unwrap();

        assert!(
            db.find_shop_by_domain(&shop.shop_domain).unwrap().is_none(),
            "shop row must be gone"
        );
        assert!(
            db.latest_event(shop.id).unwrap().is_none(),
            "events must cascade-delete with the shop"
        );
    }

    #[test]
    fn redelivered_webhook_is_an_idempotent_no_op() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("redact-twice.myshopify.com", "tok", "read_orders", 1)
            .unwrap();

        process_webhook(&db, "wh-dup", &shop.shop_domain, SHOP_REDACT, "{}").unwrap();
        assert!(db.find_shop_by_domain(&shop.shop_domain).unwrap().is_none());

        // Redelivery of the same webhook id must not error even though the
        // shop it originally referred to is already gone.
        process_webhook(&db, "wh-dup", &shop.shop_domain, SHOP_REDACT, "{}").unwrap();
    }

    #[test]
    fn app_uninstalled_marks_shop_inactive_but_keeps_data() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("uninstall-me.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        db.insert_event(shop.id, &[3u8; 40], true, 10).unwrap();

        process_webhook(&db, "wh-un-1", &shop.shop_domain, APP_UNINSTALLED, "{}").unwrap();

        let after = db.find_shop_by_domain(&shop.shop_domain).unwrap().unwrap();
        assert!(!after.is_active, "uninstall must deactivate the shop");
        assert!(
            after.uninstalled_at.is_some(),
            "uninstall must stamp uninstalled_at"
        );
        assert!(
            db.latest_event(shop.id).unwrap().is_some(),
            "data purge is shop/redact's job, not uninstall's"
        );
    }

    #[test]
    fn customer_topics_are_acknowledged_without_touching_shop_data() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("customer-topic.myshopify.com", "tok", "read_orders", 1)
            .unwrap();

        process_webhook(
            &db,
            "wh-cdr",
            &shop.shop_domain,
            CUSTOMERS_DATA_REQUEST,
            "{}",
        )
        .unwrap();
        process_webhook(&db, "wh-cr", &shop.shop_domain, CUSTOMERS_REDACT, "{}").unwrap();

        assert!(
            db.find_shop_by_domain(&shop.shop_domain).unwrap().is_some(),
            "customer-scoped topics must not delete the shop"
        );
    }
}
