//! Activating the `gaugedata-orders` web pixel for a shop.
//!
//! The pixel extension ships with the app, but Shopify only starts running
//! it for a store once the app calls `webPixelCreate` for that store. This
//! runs at install time, best-effort, next to the webhook registrations in
//! `oauth::handle_callback`. Re-running it for a shop that already has the
//! pixel is a no-op (Shopify answers with a "taken" user error, which we
//! treat as success).

use crate::config::Config;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;

/// The pixel carries no merchant-configurable settings (see
/// `extensions/gaugedata-orders/shopify.extension.toml`), but `webPixelCreate`
/// still requires a JSON settings string -- an empty object.
const MUTATION: &str = r#"
    mutation ActivateGaugeDataOrderPixel($webPixel: WebPixelInput!) {
      webPixelCreate(webPixel: $webPixel) {
        webPixel { id }
        userErrors { field message }
      }
    }
"#;

/// Best-effort: a failure here shouldn't block the merchant's install, it
/// just means Recent Orders stays empty until the next reinstall or a retry.
pub fn activate_order_pixel(shop_domain: &str, access_token: &str, client: &ShopifyClient) {
    match try_activate_order_pixel(shop_domain, access_token, client) {
        Ok(id) => tracing::info!(%shop_domain, %id, "gaugedata-orders web pixel active"),
        Err(e) => {
            tracing::warn!(%shop_domain, error = %e, "failed to activate gaugedata-orders web pixel")
        }
    }
}

/// Runs `webPixelCreate` and returns the pixel id on success. A "taken" user
/// error means the pixel is already active -- that's the state we want, so it
/// counts as success (with an empty id). Every other outcome, including a
/// top-level GraphQL error or a null `webPixelCreate` payload, is an error
/// carrying Shopify's own words.
pub fn try_activate_order_pixel(
    shop_domain: &str,
    access_token: &str,
    client: &ShopifyClient,
) -> Result<String, AppError> {
    let variables = serde_json::json!({ "webPixel": { "settings": "{}" } });

    let response = client
        .graphql(shop_domain, access_token, MUTATION, variables)
        .map_err(|e| AppError::Internal(format!("webPixelCreate call failed: {e}")))?;

    if let Some(errors) = response.get("errors").filter(|e| !e.is_null()) {
        return Err(AppError::Internal(format!(
            "webPixelCreate GraphQL error: {errors}"
        )));
    }

    let result = &response["data"]["webPixelCreate"];
    if result.is_null() {
        return Err(AppError::Internal(format!(
            "webPixelCreate returned no data (full response: {response})"
        )));
    }

    let user_errors = result["userErrors"].as_array().cloned().unwrap_or_default();
    let already_active = user_errors.iter().any(|e| {
        e["message"]
            .as_str()
            .map(|m| m.to_lowercase().contains("taken"))
            .unwrap_or(false)
    });
    if already_active {
        return Ok(String::new());
    }
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "webPixelCreate user errors: {user_errors:?}"
        )));
    }

    Ok(result["webPixel"]["id"]
        .as_str()
        .unwrap_or("(no id returned)")
        .to_string())
}
