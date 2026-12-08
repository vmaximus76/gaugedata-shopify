//! Activating the `gaugedata-orders` web pixel for a shop.
//!
//! The pixel extension ships with the app, but Shopify only starts running
//! it for a store once the app calls `webPixelCreate` for that store. This
//! runs at install time, best-effort, next to the webhook registrations in
//! `oauth::handle_callback`. Re-running it for a shop that already has the
//! pixel is a no-op: Shopify rejects the create with "The settings for this
//! web pixel has already been set", and the documented flow for that case
//! (shopify.dev, webPixelUpdate) is to look the pixel up and re-affirm it.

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

/// Returns this app's existing web pixel id for the shop, if one is on file.
const LOOKUP: &str = r#"
    query GaugeDataPixelLookup {
      webPixel { id }
    }
"#;

/// Shopify's documented companion to the "already been set" create error:
/// re-affirm the existing pixel by id with webPixelUpdate.
const UPDATE_MUTATION: &str = r#"
    mutation UpdateGaugeDataOrderPixel($id: ID!, $webPixel: WebPixelInput!) {
      webPixelUpdate(id: $id, webPixel: $webPixel) {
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

/// Runs the documented create-or-update flow and returns the pixel id.
/// 1. Look up any existing pixel for this app on the shop.
/// 2. If one exists, re-affirm it with `webPixelUpdate` (settings never
///    change, so this doubles as proof the pixel is live).
/// 3. Otherwise run `webPixelCreate`. A "taken" / "already been set" user
///    error means the pixel got created between our lookup and this call --
///    treat it as active and report the id on file. Every other outcome,
///    including a top-level GraphQL error or a null payload, is an error
///    carrying Shopify's own words.
pub fn try_activate_order_pixel(
    shop_domain: &str,
    access_token: &str,
    client: &ShopifyClient,
) -> Result<String, AppError> {
    if let Some(existing_id) = lookup_pixel(shop_domain, access_token, client)? {
        update_pixel(shop_domain, access_token, client, &existing_id)?;
        return Ok(existing_id);
    }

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
            .map(|m| {
                let m = m.to_lowercase();
                m.contains("taken") || m.contains("already been set")
            })
            .unwrap_or(false)
    });
    if already_active {
        return match lookup_pixel(shop_domain, access_token, client)? {
            Some(id) => Ok(id),
            None => Err(AppError::Internal(
                "webPixelCreate says the pixel is set but webPixel lookup found none".into(),
            )),
        };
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

/// Queries `webPixel { id }` -- Shopify answers with this app's pixel for
/// the shop, or RESOURCE_NOT_FOUND (a GraphQL error, not a null payload)
/// when none is active yet. "Not found" is the normal no-pixel state, so it
/// maps to `None` and the caller proceeds to `webPixelCreate`.
fn lookup_pixel(
    shop_domain: &str,
    access_token: &str,
    client: &ShopifyClient,
) -> Result<Option<String>, AppError> {
    let response = client
        .graphql(shop_domain, access_token, LOOKUP, serde_json::json!({}))
        .map_err(|e| AppError::Internal(format!("webPixel lookup failed: {e}")))?;

    let pixel_missing = response
        .get("errors")
        .and_then(|e| e.as_array())
        .is_some_and(|errors| {
            errors.iter().any(|e| {
                e["extensions"]["code"].as_str() == Some("RESOURCE_NOT_FOUND")
                    || e["message"]
                        .as_str()
                        .is_some_and(|m| m.contains("No web pixel was found"))
            })
        });

    if pixel_missing {
        return Ok(None);
    }

    if let Some(errors) = response.get("errors").filter(|e| !e.is_null()) {
        return Err(AppError::Internal(format!(
            "webPixel lookup GraphQL error: {errors}"
        )));
    }

    Ok(response["data"]["webPixel"]["id"]
        .as_str()
        .map(str::to_string))
}

/// Re-affirms the existing pixel via `webPixelUpdate`. Settings never change
/// (empty object), so this is a refresh, not a change to merchant data.
fn update_pixel(
    shop_domain: &str,
    access_token: &str,
    client: &ShopifyClient,
    id: &str,
) -> Result<(), AppError> {
    let variables = serde_json::json!({
        "id": id,
        "webPixel": { "settings": "{}" }
    });

    let response = client
        .graphql(shop_domain, access_token, UPDATE_MUTATION, variables)
        .map_err(|e| AppError::Internal(format!("webPixelUpdate call failed: {e}")))?;

    if let Some(errors) = response.get("errors").filter(|e| !e.is_null()) {
        return Err(AppError::Internal(format!(
            "webPixelUpdate GraphQL error: {errors}"
        )));
    }

    let result = &response["data"]["webPixelUpdate"];
    if result.is_null() {
        return Err(AppError::Internal(format!(
            "webPixelUpdate returned no data (full response: {response})"
        )));
    }

    let user_errors = result["userErrors"].as_array().cloned().unwrap_or_default();
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "webPixelUpdate user errors: {user_errors:?}"
        )));
    }

    Ok(())
}