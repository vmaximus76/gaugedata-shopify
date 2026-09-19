use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;
use crate::telemetry::authenticate_session_token;

const ACTIVE_PRODUCT_TITLES_QUERY: &str = r#"
    query ActiveProductTitles {
      products(first: 10, query: "status:active") {
        edges { node { title } }
      }
    }
"#;

/// `GET /app/products` -- the embedded dashboard's source for real product
/// titles from this shop's catalog (used to make the activity ticker read
/// "Synced: <real product>..." instead of hardcoded placeholder strings).
///
/// The Admin GraphQL API is called from here, server-side, using the shop's
/// stored access token -- never from the browser. App Bridge session tokens
/// (verified via authenticate_session_token) prove a request came from a
/// real embedded-admin session of *this* app; they are not a credential for
/// calling Shopify's Admin API directly, and the access token itself must
/// never reach client-side code.
///
/// Requires the shop to have granted `read_products` at install/reauth --
/// see product_sync.rs's doc comment for what happens for shops that
/// installed before that scope was requested (their calls here will fail
/// with a Shopify permission error until they reauthorize).
pub fn handle_app_products(
    request: &Request,
    db: &Db,
    config: &Config,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let access_token = crate::token::valid_for(db, config, shopify, shop.id)?;

    let response = shopify
        .graphql(
            &shop.shop_domain,
            &access_token,
            ACTIVE_PRODUCT_TITLES_QUERY,
            serde_json::json!({}),
        )
        .map_err(|e| AppError::Internal(format!("products query failed: {e}")))?;

    if let Some(errors) = response.get("errors") {
        return Err(AppError::Internal(format!(
            "Shopify GraphQL error (commonly means the shop hasn't granted read_products yet -- it must reauthorize via /auth/install): {errors}"
        )));
    }

    let titles: Vec<String> = response["data"]["products"]["edges"]
        .as_array()
        .map(|edges| {
            edges
                .iter()
                .filter_map(|edge| edge["node"]["title"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    serde_json::to_vec(&serde_json::json!({ "titles": titles }))
        .map_err(|e| AppError::Internal(format!("failed to serialize product titles: {e}")))
}
