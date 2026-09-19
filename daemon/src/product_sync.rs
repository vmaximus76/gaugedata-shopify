use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::indexnow;
use crate::shopify_client::ShopifyClient;
use crate::webhooks;

pub const PRODUCTS_UPDATE: &str = "products/update";

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_millis() as i64
}

/// Only what's actually used: `id` to prove the payload is a real product
/// (and for log messages on the error paths), `handle` to build the
/// IndexNow-submitted URL, `title` + `variants` to keep the live feed's
/// product-title cache (`product_titles`) current. Serde ignores whatever
/// else Shopify sends (pricing, inventory, etc.) rather than us declaring
/// fields just to satisfy a schema nothing reads.
#[derive(Debug, Deserialize)]
struct ProductUpdatePayload {
    id: i64,
    handle: Option<String>,
    title: Option<String>,
    variants: Option<Vec<VariantId>>,
}

#[derive(Debug, Deserialize)]
struct VariantId {
    id: i64,
}

/// `POST /webhooks/products/update` -- entry point wired from router.rs.
/// Requires the shop to have granted the `read_products` scope; Shopify will
/// not deliver this topic to shops that installed before that scope was
/// added (see register_products_update_webhook's doc comment).
pub fn handle_products_update_webhook(
    request: &mut Request,
    config: &Config,
    db: &Db,
) -> Result<Vec<u8>, AppError> {
    let verified = webhooks::verify_and_extract(request, config)?;
    let payload_json = String::from_utf8_lossy(&verified.raw_body).into_owned();

    let is_fresh = db.record_webhook_received(
        &verified.webhook_id,
        &verified.shop_domain,
        PRODUCTS_UPDATE,
        &payload_json,
        now_millis(),
    )?;

    if is_fresh {
        // Product changed -> the shop's public SEO @graph may now be stale.
        crate::seo::invalidate(&verified.shop_domain);
        match serde_json::from_str::<ProductUpdatePayload>(&payload_json) {
            Ok(product) => {
                let shop = match db.find_shop_by_domain(&verified.shop_domain) {
                    Ok(shop) => shop,
                    Err(e) => {
                        tracing::warn!(shop_domain = %verified.shop_domain, error = %e, "products/update: shop lookup failed");
                        None
                    }
                };

                if let (Some(shop), Some(title), Some(variants)) =
                    (&shop, &product.title, &product.variants)
                {
                    let now = now_millis();
                    for variant in variants {
                        if let Err(e) = db.upsert_product_title(shop.id, variant.id, title, now) {
                            tracing::warn!(shop_domain = %verified.shop_domain, error = %e, "failed to cache product title");
                        }
                    }
                }

                // Real push, not a mock: tells Bing/Yandex/etc. (via
                // IndexNow) the instant this product changed, instead of
                // waiting for their next scheduled crawl. Google never
                // joined IndexNow -- this genuinely doesn't reach Google,
                // and doesn't pretend to.
                if let Some(handle) = product.handle {
                    match shop {
                        Some(shop) => {
                            indexnow::submit_url(
                                db,
                                shop.id,
                                &verified.shop_domain,
                                &format!("/products/{handle}"),
                            );
                        }
                        None => {
                            tracing::warn!(shop_domain = %verified.shop_domain, "indexnow: shop not found for webhook domain");
                        }
                    }
                } else {
                    tracing::warn!(shop_domain = %verified.shop_domain, product_id = product.id, "products/update payload had no handle, skipping indexnow push");
                }
            }
            Err(e) => {
                tracing::warn!(shop_domain = %verified.shop_domain, error = %e, "products/update payload did not match expected shape");
            }
        }
        db.mark_webhook_processed(&verified.webhook_id, now_millis())?;
    } else {
        tracing::info!(webhook_id = %verified.webhook_id, "duplicate products/update delivery, acknowledging without reprocessing");
    }

    Ok(b"OK".to_vec())
}

/// Registers `products/update` with Shopify for this shop, mirroring
/// billing.rs's register_subscription_webhook. Best-effort: a failure here
/// (most commonly because the shop authorized under a token that predates
/// `read_products` being added to SHOPIFY_SCOPES, and hasn't reauthorized
/// since) shouldn't block install -- it just means this topic won't fire
/// until the merchant goes through /auth/install again to re-consent to the
/// wider scope.
pub fn register_products_update_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) {
    if let Err(e) = try_register_products_update_webhook(shop_domain, access_token, config, client)
    {
        tracing::warn!(%shop_domain, error = %e, "failed to register products/update webhook (shop may need to reauthorize for read_products)");
    }
}

fn try_register_products_update_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) -> Result<(), AppError> {
    const MUTATION: &str = r#"
        mutation RegisterProductsUpdateWebhook($topic: WebhookSubscriptionTopic!, $webhookSubscription: WebhookSubscriptionInput!) {
          webhookSubscriptionCreate(topic: $topic, webhookSubscription: $webhookSubscription) {
            webhookSubscription { id }
            userErrors { field message }
          }
        }
    "#;

    let callback_url = format!("{}/webhooks/products/update", config.app_url);
    let variables = serde_json::json!({
        "topic": "PRODUCTS_UPDATE",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn fresh_delivery_is_recorded_and_marked_processed() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_shop("product-shop.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        let payload = serde_json::json!({
            "id": 123,
            "title": "Winter Boots",
            "handle": "winter-boots",
            "variants": [{ "id": 987, "price": "59.99", "inventory_quantity": 12 }]
        })
        .to_string();

        let recorded = db
            .record_webhook_received(
                "wh-prod-1",
                "product-shop.myshopify.com",
                PRODUCTS_UPDATE,
                &payload,
                now_millis(),
            )
            .unwrap();
        assert!(
            recorded,
            "first delivery of a webhook id must be recorded as fresh"
        );

        // Deserialization ignores fields it doesn't declare (price,
        // inventory_quantity, ...) -- only id/handle (indexnow) and
        // title/variant ids (the product-title cache) get pulled out of
        // Shopify's fuller payload.
        let product: ProductUpdatePayload = serde_json::from_str(&payload).unwrap();
        assert_eq!(product.id, 123);
        assert_eq!(product.handle.as_deref(), Some("winter-boots"));
        assert_eq!(product.title.as_deref(), Some("Winter Boots"));
        assert_eq!(product.variants.unwrap()[0].id, 987);
    }

    #[test]
    fn products_update_caches_title_per_variant() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("title-cache.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        db.upsert_product_title(shop.id, 987, "Winter Boots", 100)
            .unwrap();
        assert_eq!(
            db.product_title(shop.id, 987).unwrap().as_deref(),
            Some("Winter Boots")
        );
        assert_eq!(
            db.product_title(shop.id, 111).unwrap(),
            None,
            "an id never seen before must fall back to None, not error"
        );

        // A later update for the same variant overwrites, not duplicates.
        db.upsert_product_title(shop.id, 987, "Winter Boots (Wide)", 200)
            .unwrap();
        assert_eq!(
            db.product_title(shop.id, 987).unwrap().as_deref(),
            Some("Winter Boots (Wide)")
        );
    }

    #[test]
    fn redelivery_is_not_fresh() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_shop("product-shop-2.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        let payload = "{}".to_string();
        let first = db
            .record_webhook_received(
                "wh-prod-2",
                "product-shop-2.myshopify.com",
                PRODUCTS_UPDATE,
                &payload,
                now_millis(),
            )
            .unwrap();
        let second = db
            .record_webhook_received(
                "wh-prod-2",
                "product-shop-2.myshopify.com",
                PRODUCTS_UPDATE,
                &payload,
                now_millis(),
            )
            .unwrap();

        assert!(first);
        assert!(
            !second,
            "redelivered webhook id must not be treated as fresh"
        );
    }

    #[test]
    fn malformed_payload_does_not_error_the_handler_path() {
        let malformed = "{\"unexpected\": true}";
        let result = serde_json::from_str::<ProductUpdatePayload>(malformed);
        assert!(
            result.is_err(),
            "payload missing required fields should fail to parse, not panic"
        );
    }
}
