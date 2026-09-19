//! Keeping a shop's Admin API token valid.
//!
//! Shopify stopped accepting non-expiring offline tokens from new public
//! apps, so an install now yields a 1-hour access token plus a 90-day
//! refresh token. Before any Admin API call, `valid_for` hands back a token
//! that's good right now -- refreshing and persisting a new pair first if
//! the stored one is within the safety margin of expiry. A legacy
//! non-expiring token (no `token_expires_at`) is returned untouched.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;

/// Refresh this many seconds before the token actually expires, so a call
/// that starts just under the wire still finishes with a valid token.
const REFRESH_MARGIN_SECS: i64 = 5 * 60;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before UNIX_EPOCH")
        .as_secs() as i64
}

/// An access token for `shop_id` that is valid right now.
pub fn valid_for(
    db: &Db,
    config: &Config,
    client: &ShopifyClient,
    shop_id: i64,
) -> Result<String, AppError> {
    let shop = db
        .find_shop_by_id(shop_id)?
        .ok_or_else(|| AppError::Unauthorized("unknown shop".into()))?;

    let expires_at = match shop.token_expires_at {
        // Legacy non-expiring token -- nothing to refresh.
        None => return Ok(shop.access_token),
        Some(t) => t,
    };

    if now_secs() < expires_at - REFRESH_MARGIN_SECS {
        return Ok(shop.access_token);
    }

    let refresh_token = shop
        .refresh_token
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            AppError::Unauthorized(
                "access token expired and no refresh token on file -- shop must reinstall".into(),
            )
        })?;

    if let Some(rt_exp) = shop.refresh_token_expires_at {
        if now_secs() >= rt_exp {
            return Err(AppError::Unauthorized(
                "refresh token expired -- shop must reinstall".into(),
            ));
        }
    }

    let refreshed = client
        .refresh_offline_token(config, &shop.shop_domain, refresh_token)
        .map_err(|e| AppError::Internal(format!("token refresh failed: {e}")))?;

    let now = now_secs();
    let new_expires_at = now + refreshed.expires_in.unwrap_or(3600);
    let new_refresh = refreshed.refresh_token.unwrap_or_else(|| refresh_token.to_string());
    let new_refresh_expires_at = now + refreshed.refresh_token_expires_in.unwrap_or(7_776_000);

    db.update_shop_tokens(
        shop_id,
        &refreshed.access_token,
        new_expires_at,
        &new_refresh,
        new_refresh_expires_at,
        now,
    )?;

    tracing::info!(shop = %shop.shop_domain, "refreshed expiring offline access token");
    Ok(refreshed.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_non_expiring_token_is_passed_through_untouched() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("legacy.myshopify.com", "shpat_legacy", "read_products", 1)
            .unwrap();
        assert!(shop.token_expires_at.is_none());

        let config = Config::load();
        let client = ShopifyClient::new();
        // Never calls Shopify -- the None branch returns immediately.
        assert_eq!(
            valid_for(&db, &config, &client, shop.id).unwrap(),
            "shpat_legacy"
        );
    }

    #[test]
    fn a_token_with_plenty_of_life_left_is_not_refreshed() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("fresh.myshopify.com", "shpat_fresh", "read_products", 1)
            .unwrap();
        let now = now_secs();
        db.update_shop_tokens(shop.id, "shpat_fresh", now + 3600, "shprt_x", now + 7_776_000, now)
            .unwrap();

        let config = Config::load();
        let client = ShopifyClient::new();
        assert_eq!(
            valid_for(&db, &config, &client, shop.id).unwrap(),
            "shpat_fresh"
        );
    }

    #[test]
    fn near_expiry_with_no_refresh_token_is_an_error_not_a_panic() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("stuck.myshopify.com", "shpat_old", "read_products", 1)
            .unwrap();
        let now = now_secs();
        // Expired 10 min ago, and upsert_shop cleared the refresh token.
        db.update_shop_tokens(shop.id, "shpat_old", now - 600, "", now + 1000, now)
            .unwrap();
        // Blank refresh token -> treated as absent.
        let s = db.find_shop_by_id(shop.id).unwrap().unwrap();
        assert_eq!(s.refresh_token.as_deref(), Some(""));

        let config = Config::load();
        let client = ShopifyClient::new();
        let err = valid_for(&db, &config, &client, shop.id);
        assert!(err.is_err(), "expected an error, got {err:?}");
    }
}
