//! Control plane: the Permission Registry, the Scout alert feed's
//! approve/dismiss lifecycle, and the audit-log reader. All endpoints are
//! session-token authenticated (embedded admin only) and every mutation
//! writes an `audit_log` row.

use std::io::Read;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tiny_http::Request;

use crate::actions;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;
use crate::telemetry::authenticate_session_token;

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_millis() as i64
}

fn read_body(request: &mut Request) -> String {
    let mut body = String::new();
    let _ = request.as_reader().read_to_string(&mut body);
    body
}

/// Tiny `{"key":"value"}` string-field extractor — same style as the rest of
/// the daemon, avoids a serde round-trip for two-field bodies.
fn json_field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let after = body.split(&needle).nth(1)?;
    let after = after.trim_start().strip_prefix(':')?.trim_start();
    if let Some(rest) = after.strip_prefix('"') {
        Some(&rest[..rest.find('"')?])
    } else {
        // bare token (bool / number)
        let end = after
            .find(|c: char| c == ',' || c == '}' || c.is_whitespace())
            .unwrap_or(after.len());
        Some(&after[..end])
    }
}

// ---------------------------------------------------------------------------
// Permission Registry
// ---------------------------------------------------------------------------

const TOGGLE_KEYS: [&str; 5] = [
    // Live Scout Actions -- autonomous upkeep, never price/discounts.
    "autonomous_seo_update", // fill blank collection meta descriptions
    "autonomous_fill_seo",   // fill blank product meta descriptions
    "autonomous_fill_alt",   // fill blank image alt text
    "scout_check_links",     // daily broken-link scan (reports only)
    // One-time onboarding flag the modal sets. Not a preference like the
    // others, but set_store_setting's generic column upsert handles it.
    "search_console_onboarded",
];

/// `GET /app/settings` — the Control Room's toggle state.
pub fn handle_get_settings(
    request: &Request,
    db: &Db,
    config: &Config,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let settings = db.store_settings(shop.id)?;
    serde_json::to_vec(&settings).map_err(|e| AppError::Internal(e.to_string()))
}

/// `POST /app/settings` — body `{"key":"autonomous_sale_push","value":true}`.
/// One toggle per call so each flip is its own audited decision.
pub fn handle_set_setting(
    request: &mut Request,
    db: &Db,
    config: &Config,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let body = read_body(request);

    let key = json_field(&body, "key")
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?
        .to_string();
    if !TOGGLE_KEYS.contains(&key.as_str()) {
        return Err(AppError::BadRequest(format!("unknown setting {key}")));
    }
    let value = matches!(json_field(&body, "value"), Some("true"));

    let now = now_millis();
    db.set_store_setting(shop.id, &key, value, &shop.shop_domain, now)?;
    db.append_audit(
        shop.id,
        "merchant",
        "setting_changed",
        Some(&format!("{key} = {value}")),
        Some(&body),
        now,
    )?;

    let settings = db.store_settings(shop.id)?;
    serde_json::to_vec(&settings).map_err(|e| AppError::Internal(e.to_string()))
}

// ---------------------------------------------------------------------------
// Scout alert feed
// ---------------------------------------------------------------------------

/// `GET /app/alerts?status=pending` — the Scout feed. Defaults to pending.
pub fn handle_get_alerts(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let status = query
        .split('&')
        .find_map(|p| p.strip_prefix("status="))
        .unwrap_or("pending");
    let status = match status {
        "pending" | "approved" | "dismissed" | "executed" => status,
        _ => "pending",
    };
    let alerts = db.alerts_by_status(shop.id, status, 100)?;
    serde_json::to_vec(&alerts).map_err(|e| AppError::Internal(e.to_string()))
}

/// `POST /app/alerts/act` — body `{"id":42,"decision":"approve"|"dismiss"}`.
/// Dismissing just records the human decision. Approving does too, and then
/// replays the alert's `recommended_action_json` through the same execution
/// path as the Act panel's direct dispatch (`actions::execute_action`) — so
/// approving a Scout finding actually does the thing, not just marks it
/// approved. Either decision counts as human intervention for that alert.
pub fn handle_alert_decision(
    request: &mut Request,
    db: &Db,
    config: &Config,
    shopify: Arc<ShopifyClient>,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let body = read_body(request);

    let id: i64 = json_field(&body, "id")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| AppError::BadRequest("missing or bad id".into()))?;
    let decision = json_field(&body, "decision").unwrap_or("");
    let new_status = match decision {
        "approve" => "approved",
        "dismiss" => "dismissed",
        _ => {
            return Err(AppError::BadRequest(
                "decision must be approve or dismiss".into(),
            ))
        }
    };

    let alert = db.find_alert(shop.id, id)?.ok_or(AppError::NotFound)?;

    let now = now_millis();
    let changed = db.resolve_alert(shop.id, id, new_status, "merchant", now)?;
    if changed == 0 {
        // Already resolved by a prior click — idempotent success.
        return Ok(br#"{"ok":true,"status":"already_resolved"}"#.to_vec());
    }

    db.append_audit(
        shop.id,
        "merchant",
        &format!("alert_{new_status}"),
        Some(&alert.title),
        Some(&alert.recommended_action_json),
        now,
    )?;

    if new_status != "approved" {
        return Ok(format!(r#"{{"ok":true,"status":"{new_status}"}}"#).into_bytes());
    }

    // Scout never touches money. A price or discount finding is a prompt to
    // act, not an action -- the merchant sets the numbers and runs it
    // themselves on the Real-Time Action page. Approving it just clears the
    // finding; the dashboard routes them there.
    let json = &alert.recommended_action_json;
    if json.contains("\"price_adjust\"") || json.contains("\"sale_push\"") {
        return Ok(
            br#"{"ok":true,"status":"approved","execution":{"accepted":true,"executed":false,"status":"handoff","note":"Set this up on the Real-Time Action page."}}"#
                .to_vec(),
        );
    }

    // Execution failing doesn't undo the approval decision -- the merchant
    // already said yes; a Shopify hiccup is retried by hand, not by
    // silently reverting their choice. execute_action's own error branches
    // already write their own audit rows explaining what happened.
    let exec_note = match actions::execute_action(&alert.recommended_action_json, &shop, db, config, shopify)
    {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            tracing::warn!(error = %e, alert_id = id, "approved alert failed to execute");
            format!(r#"{{"accepted":false,"executed":false,"note":"{e}"}}"#)
        }
    };

    Ok(format!(
        r#"{{"ok":true,"status":"{new_status}","execution":{exec_note}}}"#
    )
    .into_bytes())
}

// ---------------------------------------------------------------------------
// Audit log
// ---------------------------------------------------------------------------

/// `GET /app/audit?limit=` — Control Room audit viewer.
pub fn handle_get_audit(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let limit = query
        .split('&')
        .find_map(|p| p.strip_prefix("limit="))
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let entries = db.recent_audit(shop.id, limit)?;
    serde_json::to_vec(&entries).map_err(|e| AppError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_field_reads_strings_and_bare_tokens() {
        let body = r#"{"key":"autonomous_sale_push","value":true,"id":42}"#;
        assert_eq!(json_field(body, "key"), Some("autonomous_sale_push"));
        assert_eq!(json_field(body, "value"), Some("true"));
        assert_eq!(json_field(body, "id"), Some("42"));
        assert_eq!(json_field(body, "missing"), None);
    }

    #[test]
    fn settings_roundtrip_and_audit() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("s.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        let defaults = db.store_settings(shop.id).unwrap();
        assert!(!defaults.autonomous_fill_seo, "autonomous upkeep is off until turned on");
        assert!(!defaults.scout_check_links, "the link scan is off by default");

        db.set_store_setting(shop.id, "autonomous_fill_seo", true, "s.myshopify.com", 100)
            .unwrap();
        db.append_audit(shop.id, "merchant", "setting_changed", None, None, 100)
            .unwrap();

        let after = db.store_settings(shop.id).unwrap();
        assert!(after.autonomous_fill_seo);
        assert!(!after.autonomous_fill_alt);
        assert_eq!(db.recent_audit(shop.id, 10).unwrap().len(), 1);
    }

    #[test]
    fn alert_lifecycle_is_idempotent() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("a.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        db.insert_alert(
            shop.id,
            "cart_hesitation",
            "medium",
            "Run a 48-hour sale",
            "Views up, carts empty.",
            r#"{"type":"price_adjust","target":"products/x","value":"10%"}"#,
            "price_adjust:products/x",
            10,
        )
        .unwrap();

        // Duplicate pending suggestion is ignored.
        db.insert_alert(
            shop.id,
            "cart_hesitation",
            "medium",
            "Run a 48-hour sale",
            "Views up, carts empty.",
            "{}",
            "price_adjust:products/x",
            11,
        )
        .unwrap();

        let pending = db.alerts_by_status(shop.id, "pending", 50).unwrap();
        assert_eq!(pending.len(), 1);

        let id = pending[0].id;
        assert_eq!(
            db.resolve_alert(shop.id, id, "approved", "merchant", 20)
                .unwrap(),
            1
        );
        // Second resolve is a no-op.
        assert_eq!(
            db.resolve_alert(shop.id, id, "dismissed", "merchant", 21)
                .unwrap(),
            0
        );
        assert_eq!(
            db.alerts_by_status(shop.id, "approved", 50).unwrap().len(),
            1
        );
    }
}
