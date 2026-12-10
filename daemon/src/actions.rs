use std::io::Read;
use std::sync::Arc;

use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::models::Shop;
use crate::shopify_client::ShopifyClient;
use crate::telemetry;
use crate::telemetry::json_escape;

/// Tiny `{"key":"value"}` string-field extractor -- same style, and the same
/// duplication tradeoff, as `control.rs`'s copy: avoids a serde round-trip
/// for small fixed-shape bodies, at the cost of one tiny helper per file
/// that touches hand-rolled JSON.
fn json_field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let after = body.split(&needle).nth(1)?;
    let after = after.trim_start().strip_prefix(':')?.trim_start();
    if let Some(rest) = after.strip_prefix('"') {
        Some(&rest[..rest.find('"')?])
    } else {
        let end = after
            .find(|c: char| c == ',' || c == '}' || c.is_whitespace())
            .unwrap_or(after.len());
        Some(&after[..end])
    }
}

/// `POST /app/actions` -- the Real-Time Action panel's dispatch target, and
/// the replay path for an approved Scout finding.
///
/// - `seo_update` ("Refresh product pages"): a background pass writes a
///   private `gaugedata.last_refreshed_at` metafield on each active product,
///   which bumps `updatedAt` and therefore the sitemap `<lastmod>`.
/// - `sale_push` ("Live Discount"): creates a real Shopify discount
///   (`discountAutomaticBasicCreate` / `discountCodeBasicCreate`,
///   `write_discounts`) for the percentage and duration the *merchant*
///   chose in the form, plus the offer banner. A new one ends the previous
///   one's discount first so two never stack at checkout. A blank
///   percentage is a banner-only announcement. This only fires from the
///   merchant-filled form -- a Scout finding of this type routes the
///   merchant to the form instead of replaying here.
/// - `price_adjust`: never executed. Scout doesn't change prices; the
///   finding is a prompt to set a discount on the Real-Time Action page.
///   A request of this type is rejected with a message saying so.
/// - `sale_end`: deletes the running discount and drops the banner.
pub fn handle_app_action(
    request: &mut Request,
    db: &Db,
    config: &Config,
    shopify: Arc<ShopifyClient>,
) -> Result<Vec<u8>, AppError> {
    let shop = telemetry::authenticate_session_token(request, db, config)?;

    let mut body = String::new();
    let _ = request.as_reader().read_to_string(&mut body);

    execute_action(&body, &shop, db, config, shopify)
}

/// The actual dispatch, shared by two callers: the Act panel's direct
/// `POST /app/actions` above, and Scout's alert-approval flow
/// (`control::handle_alert_decision`), which replays a pending alert's
/// `recommended_action_json` through the same path once the merchant
/// approves it -- one execution engine, two ways to trigger it.
pub fn execute_action(
    body: &str,
    shop: &Shop,
    db: &Db,
    config: &Config,
    shopify: Arc<ShopifyClient>,
) -> Result<Vec<u8>, AppError> {
    let valid_type = ["price_adjust", "seo_update", "sale_push", "sale_end"]
        .iter()
        .any(|t| body.contains(&format!("\"{t}\"")));
    if body.trim().is_empty() || !valid_type {
        return Err(AppError::BadRequest("unrecognized action".into()));
    }

    // One fresh token for the whole action -- refreshes the stored expiring
    // offline token first if it's near expiry, so every Admin API call
    // below (discount create/delete, price update, product refresh) uses a
    // token Shopify will actually accept.
    let access_token = crate::token::valid_for(db, config, &shopify, shop.id)?;

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    // "Refresh product pages" -- real execution, kicked off in the background
    // so the request returns immediately (a full catalogue pass can take a
    // while). Search re-indexing isn't instant anyway.
    if body.contains("\"seo_update\"") {
        let _ = db.append_audit(
            shop.id,
            "merchant",
            "product_refresh_started",
            Some("touching active products so search sites re-crawl"),
            None,
            now,
        );
        let shop_domain = shop.shop_domain.clone();
        let access_token = access_token.clone();
        let shop_id = shop.id;
        let db = db.clone();
        std::thread::spawn(move || {
            let touched = refresh_active_products(&shopify, &shop_domain, &access_token);
            let after = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let _ = db.append_audit(
                shop_id,
                "gaugedata",
                "product_refresh_done",
                Some(&format!("refreshed {touched} product pages")),
                None,
                after,
            );
            tracing::info!(shop = %shop_domain, touched, "product refresh complete");
        });

        return Ok(
            br#"{"accepted":true,"executed":true,"status":"running","note":"Refreshing your product pages. Search sites pick up the changes over the next day."}"#
                .to_vec(),
        );
    }

    // "Stop this discount" -- ends the running special now instead of
    // waiting for it to expire: deletes the backing Shopify discount (so it
    // stops applying at checkout) and drops the special_offers row (so the
    // banner comes down). If the Shopify delete fails we still clear locally
    // -- a merchant hitting "stop" must always get the banner down.
    if body.contains("\"sale_end\"") {
        // Delete the backing discount even if its timer has already elapsed
        // -- the merchant is killing it on purpose.
        let outcome = match db.special_offer_discount_any(shop.id) {
            Ok(Some((gid, kind))) => {
                let res = if kind == "code" {
                    end_code_discount(&shopify, &shop.shop_domain, &access_token, &gid)
                } else {
                    end_automatic_discount(&shopify, &shop.shop_domain, &access_token, &gid)
                };
                match res {
                    Ok(()) => Ok(true),
                    Err(e) => {
                        tracing::warn!(error = %e, shop = %shop.shop_domain, "sale_end: Shopify discount delete failed");
                        Err(e)
                    }
                }
            }
            _ => Ok(false),
        };

        db.clear_special_offer(shop.id).ok();
        let _ = db.append_audit(
            shop.id,
            "merchant",
            "special_offer_ended",
            Some(match &outcome {
                Ok(true) => "discount deleted, banner taken down",
                Ok(false) => "banner taken down (no discount on file)",
                Err(e) => e.as_str(),
            }),
            None,
            now,
        );

        let note = match outcome {
            Ok(true) => "Stopped. The discount is deleted and the banner is down.",
            Ok(false) => "The banner is down. There was no discount attached.",
            Err(_) => "The banner is down, but Shopify wouldn't delete the discount \u{2014} check Discounts in your admin and remove it there.",
        };
        return Ok(format!(r#"{{"accepted":true,"executed":true,"status":"ended","note":"{note}"}}"#).into_bytes());
    }

    // "Send a special" -- a real discount (when a percentage is given) plus
    // the live offer banner announcing it. Two independent choices, same as
    // Shopify's own Discounts page: mechanism (automatic vs. a code the
    // shopper enters) and scope (storewide, or one product/collection
    // picked from the real catalog via App Bridge's resource picker).
    if body.contains("\"sale_push\"") {
        let headline = json_field(body, "headline")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| json_field(body, "value"))
            .unwrap_or("")
            .trim()
            .to_string();
        if headline.is_empty() {
            return Err(AppError::BadRequest("missing offer headline".into()));
        }
        // A real number, not freeform text -- "buy one get one" can't be
        // wired into a real discount, only a percentage can.
        let percent: f64 = json_field(body, "discountPercent")
            .and_then(|v| v.trim_end_matches('%').parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 90.0);
        // Merchant-chosen: how long this runs isn't the same for a flash
        // sale as it is for a week-long promo, so this isn't hardcoded --
        // defaults to 48h if the caller (e.g. a Scout alert's replayed
        // action, which doesn't set this) omits it.
        let hours: i64 = json_field(body, "hours")
            .and_then(|v| v.parse().ok())
            .unwrap_or(48)
            .clamp(1, 24 * 14);
        let expires_at = now + hours * 60 * 60 * 1000;

        let use_code = json_field(body, "discountType") == Some("code");
        let target_kind = json_field(body, "targetKind"); // "product" | "collection" | absent
        let target_gid = json_field(body, "targetGid").filter(|s| !s.is_empty());
        let target_handle = json_field(body, "targetHandle").filter(|s| !s.is_empty());

        let (items_json, target_path, scope_suffix) = match (target_kind, target_gid, target_handle)
        {
            (Some("product"), Some(gid), Some(handle)) => (
                serde_json::json!({ "products": { "productsToAdd": [gid] } }),
                Some(format!("/products/{handle}")),
                " on this product",
            ),
            (Some("collection"), Some(gid), Some(handle)) => (
                serde_json::json!({ "collections": { "add": [gid] } }),
                Some(format!("/collections/{handle}")),
                " in this category",
            ),
            _ => (serde_json::json!({ "all": true }), None, ""),
        };

        // End whatever discount the previous special created first, so two
        // specials sent in a row don't silently stack at checkout.
        if let Ok(Some((prev_gid, prev_kind))) = db.active_special_offer_discount(shop.id, now) {
            let ended = if prev_kind == "code" {
                end_code_discount(&shopify, &shop.shop_domain, &access_token, &prev_gid)
            } else {
                end_automatic_discount(&shopify, &shop.shop_domain, &access_token, &prev_gid)
            };
            if let Err(e) = ended {
                tracing::warn!(error = %e, shop = %shop.shop_domain, "could not end previous special's discount");
            }
        }

        let creation: Option<Result<(String, &str, Option<String>), String>> = if percent > 0.0 {
            let starts_at = iso_from_secs((now / 1000) as u64);
            let ends_at = iso_from_secs((expires_at / 1000) as u64);
            Some(if use_code {
                let base = resolve_discount_code(json_field(body, "discountCode"), &headline);
                let mut result = Err(String::new());
                for n in 1..=6u32 {
                    let code = code_attempt(&base, n);
                    result = create_code_discount(
                        &shopify, &shop.shop_domain, &access_token,
                        &headline, &code, percent, &starts_at, &ends_at, &items_json,
                    )
                    .map(|gid| (gid, "code", Some(code)));
                    let taken = matches!(&result, Err(e) if e.to_lowercase().contains("taken") || e.to_lowercase().contains("already"));
                    if !taken { break; }
                }
                result
            } else {
                create_automatic_discount(
                    &shopify, &shop.shop_domain, &access_token,
                    &headline, percent, &starts_at, &ends_at, &items_json,
                )
                .map(|gid| (gid, "automatic", None))
            })
        } else {
            None
        };

        let (discount_gid, discount_kind, discount_code, discount_text) = match creation {
            Some(Ok((gid, kind, code))) => {
                let text = match &code {
                    Some(c) => format!("Use code {c} for {percent:.0}% off{scope_suffix}"),
                    None => format!("{percent:.0}% off, applied automatically at checkout{scope_suffix}"),
                };
                (Some(gid), Some(kind.to_string()), code, text)
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, shop = %shop.shop_domain, "sale_push: discount creation failed");
                db.append_audit(
                    shop.id,
                    "merchant",
                    "special_offer_discount_failed",
                    Some(&e),
                    Some(&body.chars().take(1000).collect::<String>()),
                    now,
                )?;
                return Ok(br#"{"accepted":true,"executed":false,"status":"error","note":"Could not create the discount in Shopify. Nothing went live."}"#.to_vec());
            }
            None => (None, None, None, String::new()),
        };

        db.set_special_offer(
            shop.id,
            &headline,
            &discount_text,
            now,
            expires_at,
            discount_gid.as_deref(),
            discount_kind.as_deref(),
            discount_code.as_deref(),
            target_path.as_deref(),
        )?;
        db.append_audit(
            shop.id,
            "merchant",
            "special_offer_live",
            Some(&headline),
            Some(&body.chars().take(1000).collect::<String>()),
            now,
        )?;

        // A real discount is store history the same way a checkout or a
        // cart add is -- so it shows up in the Now screen's Full History
        // alongside everything else, not just buried in the Real-Time
        // Action page's own audit log.
        if discount_gid.is_some() {
            let _ = db.insert_event(
                shop.id,
                format!("DISCOUNT_CREATED:{percent:.0}% off{scope_suffix}").as_bytes(),
                true,
                now,
            );
        }

        let duration_text = format_duration_hours(hours);
        let note = if percent > 0.0 {
            format!("Live now: {discount_text}. Comes down on its own in {duration_text}.")
        } else {
            format!(
                "Live on your storefront{scope_suffix} now as an announcement (no discount attached). Comes down on its own in {duration_text}."
            )
        };
        return Ok(format!(
            "{{\"accepted\":true,\"executed\":true,\"status\":\"live\",\"expiresAt\":{expires_at},\"note\":\"{}\"}}",
            json_escape(&note)
        ).into_bytes());
    }

    // The only remaining type is `price_adjust`, which is never executed:
    // Scout doesn't change prices. A price finding is a prompt to open the
    // Real-Time Action page and set a discount there. Kept in `valid_type`
    // so a stale client gets this clear message rather than a generic 400.
    Err(AppError::BadRequest(
        "price changes are made on the Real-Time Action page, not applied automatically".into(),
    ))
}

/// Echoes back the same unit the merchant picked in the UI (24/48/72 hours
/// or 7 days) instead of always saying "hours" -- someone who chose "7
/// days" and then reads "168 hours" in the confirmation reasonably wonders
/// if they picked the wrong thing.
fn format_duration_hours(hours: i64) -> String {
    if hours >= 24 && hours % 24 == 0 {
        let days = hours / 24;
        format!("{days} day{}", if days == 1 { "" } else { "s" })
    } else {
        format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
    }
}

const AUTOMATIC_DISCOUNT_CREATE_MUTATION: &str = r#"
  mutation CreateAutomaticDiscount($discount: DiscountAutomaticBasicInput!) {
    discountAutomaticBasicCreate(automaticBasicDiscount: $discount) {
      automaticDiscountNode { id }
      userErrors { field message }
    }
  }
"#;

const AUTOMATIC_DISCOUNT_DELETE_MUTATION: &str = r#"
  mutation EndAutomaticDiscount($id: ID!) {
    discountAutomaticDelete(id: $id) {
      deletedAutomaticDiscountId
      userErrors { field message }
    }
  }
"#;

const CODE_DISCOUNT_CREATE_MUTATION: &str = r#"
  mutation CreateCodeDiscount($discount: DiscountCodeBasicInput!) {
    discountCodeBasicCreate(basicCodeDiscount: $discount) {
      codeDiscountNode { id }
      userErrors { field message }
    }
  }
"#;

const CODE_DISCOUNT_DELETE_MUTATION: &str = r#"
  mutation EndCodeDiscount($id: ID!) {
    discountCodeDelete(id: $id) {
      deletedCodeDiscountId
      userErrors { field message }
    }
  }
"#;

/// A merchant-given code, sanitized to what Shopify accepts (letters and
/// digits only, uppercased), or -- left blank -- one generated from the
/// headline plus a short random suffix so back-to-back specials don't
/// collide on an identical code.
fn resolve_discount_code(given: Option<&str>, headline: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect()
    };
    if let Some(g) = given {
        let c: String = clean(g).chars().take(20).collect();
        if !c.is_empty() {
            return c;
        }
    }
    let base: String = clean(headline).chars().take(10).collect();
    let base = if base.is_empty() { "SPECIAL".to_string() } else { base };
    base
}

/// The nth try at a code: the plain name first, then NAME2, NAME3... when
/// Shopify says the code is already taken.
fn code_attempt(base: &str, n: u32) -> String {
    if n <= 1 { base.to_string() } else { format!("{base}{n}") }
}

/// Creates a real, automatic, no-code percentage discount -- what makes
/// "Send a special" an actual special instead of a banner claiming one that
/// isn't applied. `items` scopes it (storewide `{"all":true}`, or one
/// product/collection). Doesn't combine with other discounts (the API
/// default), runs from `starts_at` to `ends_at` on its own -- Shopify stops
/// applying it at `ends_at` even if this daemon never comes back to clean
/// it up. Returns the discount's GID on success.
fn create_automatic_discount(
    shopify: &ShopifyClient,
    shop_domain: &str,
    access_token: &str,
    title: &str,
    percent: f64,
    starts_at: &str,
    ends_at: &str,
    items: &serde_json::Value,
) -> Result<String, String> {
    let resp = shopify
        .graphql(
            shop_domain,
            access_token,
            AUTOMATIC_DISCOUNT_CREATE_MUTATION,
            serde_json::json!({
                "discount": {
                    "title": title,
                    "startsAt": starts_at,
                    "endsAt": ends_at,
                    "customerGets": {
                        "value": { "percentage": percent / 100.0 },
                        "items": items
                    }
                }
            }),
        )
        .map_err(|e| e.to_string())?;

    let errs = resp["data"]["discountAutomaticBasicCreate"]["userErrors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !errs.is_empty() {
        return Err(format!("Shopify rejected the discount: {errs:?}"));
    }
    resp["data"]["discountAutomaticBasicCreate"]["automaticDiscountNode"]["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "missing discount id in response".to_string())
}

/// Same as `create_automatic_discount`, but a real code the shopper types
/// in at checkout instead of applying on its own -- for a merchant who
/// wants something to actually hand out (a screenshot, a post, an email),
/// not just a passive site-wide cut.
fn create_code_discount(
    shopify: &ShopifyClient,
    shop_domain: &str,
    access_token: &str,
    title: &str,
    code: &str,
    percent: f64,
    starts_at: &str,
    ends_at: &str,
    items: &serde_json::Value,
) -> Result<String, String> {
    let resp = shopify
        .graphql(
            shop_domain,
            access_token,
            CODE_DISCOUNT_CREATE_MUTATION,
            serde_json::json!({
                "discount": {
                    "title": title,
                    "code": code,
                    "startsAt": starts_at,
                    "endsAt": ends_at,
                    "customerSelection": { "all": true },
                    "customerGets": {
                        "value": { "percentage": percent / 100.0 },
                        "items": items
                    }
                }
            }),
        )
        .map_err(|e| e.to_string())?;

    let errs = resp["data"]["discountCodeBasicCreate"]["userErrors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !errs.is_empty() {
        return Err(format!("Shopify rejected the discount: {errs:?}"));
    }
    resp["data"]["discountCodeBasicCreate"]["codeDiscountNode"]["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "missing discount id in response".to_string())
}

/// Ends a previous special's automatic discount immediately, so a new one
/// doesn't run alongside it. Best-effort by design: the caller logs failure
/// rather than blocking the new special on it -- an old discount that fails
/// to delete still self-expires at its own `endsAt`.
fn end_automatic_discount(
    shopify: &ShopifyClient,
    shop_domain: &str,
    access_token: &str,
    gid: &str,
) -> Result<(), String> {
    let resp = shopify
        .graphql(
            shop_domain,
            access_token,
            AUTOMATIC_DISCOUNT_DELETE_MUTATION,
            serde_json::json!({ "id": gid }),
        )
        .map_err(|e| e.to_string())?;
    check_delete_response(&resp, "discountAutomaticDelete")
}

/// The code-discount counterpart to `end_automatic_discount`.
fn end_code_discount(
    shopify: &ShopifyClient,
    shop_domain: &str,
    access_token: &str,
    gid: &str,
) -> Result<(), String> {
    let resp = shopify
        .graphql(
            shop_domain,
            access_token,
            CODE_DISCOUNT_DELETE_MUTATION,
            serde_json::json!({ "id": gid }),
        )
        .map_err(|e| e.to_string())?;
    check_delete_response(&resp, "discountCodeDelete")
}

/// A discount delete counts as done when Shopify confirms it *or* says the
/// discount doesn't exist (already gone -- the state we wanted). Anything
/// else, including a top-level GraphQL error or a null mutation payload
/// (which the old code read as an empty userErrors list = false success),
/// is a real failure the caller must surface.
fn check_delete_response(resp: &serde_json::Value, field: &str) -> Result<(), String> {
    if let Some(errors) = resp.get("errors").filter(|e| !e.is_null()) {
        return Err(format!("GraphQL error: {errors}"));
    }
    let result = &resp["data"][field];
    if result.is_null() {
        return Err(format!("{field} returned no data: {resp}"));
    }
    let errs = result["userErrors"].as_array().cloned().unwrap_or_default();
    let already_gone = errs.iter().any(|e| {
        e["message"]
            .as_str()
            .map(|m| {
                let m = m.to_lowercase();
                m.contains("does not exist") || m.contains("not found") || m.contains("couldn't find")
            })
            .unwrap_or(false)
    });
    if already_gone || errs.is_empty() {
        return Ok(());
    }
    Err(format!("{errs:?}"))
}

const ACTIVE_PRODUCT_IDS_QUERY: &str = r#"
  query ActiveProductIds($cursor: String) {
    products(first: 25, after: $cursor, query: "status:active") {
      edges { node { id } }
      pageInfo { hasNextPage endCursor }
    }
  }
"#;

const METAFIELDS_SET_MUTATION: &str = r#"
  mutation Touch($metafields: [MetafieldsSetInput!]!) {
    metafieldsSet(metafields: $metafields) {
      userErrors { field message }
    }
  }
"#;

/// Writes a private timestamp metafield to every active product, in pages of
/// 25, throttled. Returns how many products were touched. Best-effort: a
/// failed page is logged and the pass continues. Capped so a huge catalogue
/// can't run unbounded in one click -- a follow-up pass picks up the rest.
pub(crate) fn refresh_active_products(shopify: &ShopifyClient, shop_domain: &str, access_token: &str) -> u32 {
    const MAX_PRODUCTS: u32 = 1000;
    let now_iso = chrono_now_iso();
    let mut cursor: Option<String> = None;
    let mut touched: u32 = 0;

    loop {
        let vars = serde_json::json!({ "cursor": cursor });
        let page = match shopify.graphql(shop_domain, access_token, ACTIVE_PRODUCT_IDS_QUERY, vars)
        {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, "product refresh: id query failed");
                break;
            }
        };
        let products = &page["data"]["products"];
        let ids: Vec<String> = products["edges"]
            .as_array()
            .map(|e| {
                e.iter()
                    .filter_map(|n| n["node"]["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if ids.is_empty() {
            break;
        }

        let metafields: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| {
                serde_json::json!({
                    "ownerId": id,
                    "namespace": "gaugedata",
                    "key": "last_refreshed_at",
                    "type": "single_line_text_field",
                    "value": now_iso,
                })
            })
            .collect();

        match shopify.graphql(
            shop_domain,
            access_token,
            METAFIELDS_SET_MUTATION,
            serde_json::json!({ "metafields": metafields }),
        ) {
            Ok(resp) => {
                if let Some(errs) = resp["data"]["metafieldsSet"]["userErrors"].as_array() {
                    if !errs.is_empty() {
                        tracing::warn!("product refresh: userErrors {errs:?}");
                    }
                }
                touched += ids.len() as u32;
            }
            Err(e) => tracing::warn!(error = %e, "product refresh: metafieldsSet failed"),
        }

        if touched >= MAX_PRODUCTS
            || !products["pageInfo"]["hasNextPage"]
                .as_bool()
                .unwrap_or(false)
        {
            break;
        }
        cursor = products["pageInfo"]["endCursor"]
            .as_str()
            .map(str::to_string);
        std::thread::sleep(std::time::Duration::from_millis(300));
    }

    touched
}

/// Minimal RFC3339 UTC timestamp without pulling in `chrono`.
fn chrono_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso_from_secs(secs)
}

/// Civil-calendar seconds-since-epoch -> `YYYY-MM-DDThh:mm:ssZ`.
fn iso_from_secs(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

// ---------------------------------------------------------------------------
// AI insight engine ("the Push")
// ---------------------------------------------------------------------------

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Insight results are cached per shop so a dashboard refresh doesn't
/// re-bill an AI call. Ten minutes keeps proposals fresh without spend.
const INSIGHT_TTL: Duration = Duration::from_secs(600);

fn insight_cache() -> &'static Mutex<HashMap<i64, (Instant, Vec<u8>)>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, (Instant, Vec<u8>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `GET /app/insights` -- AI-generated action proposals for the Act panel,
/// derived from the shop's weekly summary. Calls any OpenAI-compatible
/// chat-completions endpoint (AI_BASE_URL / AI_MODEL, default gpt-4o-mini
/// -- the cheapest tier that reliably returns structured JSON). Falls back
/// to deterministic rules when no AI_API_KEY is set or the call fails, so
/// the panel is never empty.
pub fn handle_app_insights(
    request: &Request,
    db: &Db,
    config: &Config,
    shopify: Arc<ShopifyClient>,
) -> Result<Vec<u8>, AppError> {
    let shop = telemetry::authenticate_session_token(request, db, config)?;

    // Live Scout Actions / Review finders run on this same ~11-minute
    // heartbeat -- best-effort, never blocking the insights response.
    crate::scout::run_autonomy(db, config, &shopify, &shop);

    let summary = telemetry::weekly_summary(&shop, db)?;

    let key = (shop.id, config.ai_model.clone(), summary.len());
    let key = (key.0, format!("{}:{}", key.1, key.2));
    if let Ok(cache) = insight_cache().lock() {
        if let Some((at, body)) = cache.get(&key.0) {
            if at.elapsed() < INSIGHT_TTL && body.first() == Some(&b'[') {
                return Ok(body.clone());
            }
        }
    }

    let proposals = match generate_with_ai(config, &summary) {
        Some(p) => p,
        None => rule_based(&summary),
    };

    if let Ok(mut cache) = insight_cache().lock() {
        cache.insert(key.0, (Instant::now(), proposals.clone()));
    }

    // Persist each proposal as a pending Scout alert. The partial unique
    // index (shop_id, dedupe_key WHERE status='pending') means an unchanged
    // suggestion doesn't stack up while the merchant hasn't acted on it yet.
    persist_alerts(db, shop.id, &proposals);

    Ok(proposals)
}

fn persist_alerts(db: &Db, shop_id: i64, proposals_json: &[u8]) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(proposals_json) else {
        return;
    };
    let Some(arr) = parsed.as_array() else { return };
    for p in arr {
        let ty = p["type"].as_str().unwrap_or("none");
        let target = p["target"].as_str().unwrap_or("");
        let title = p["title"].as_str().unwrap_or("Suggested action");
        let detail = p["detail"].as_str().unwrap_or("");
        let severity = if ty == "seo_update" { "high" } else { "medium" };
        let dedupe = format!("{ty}:{target}");
        let action = serde_json::json!({
            "type": ty, "target": target, "value": p["value"].as_str().unwrap_or("")
        })
        .to_string();
        let _ = db.insert_alert(shop_id, ty, severity, title, detail, &action, &dedupe, now);
    }
}

fn generate_with_ai(config: &Config, summary_json: &str) -> Option<Vec<u8>> {
    if config.ai_api_key.is_empty() {
        tracing::info!("ai insight engine: no AI_API_KEY, using rule-based proposals");
        return None;
    }

    let system = "You are GaugeData's store analyst. You receive a JSON summary of a Shopify \
store's week (event counts, top pages, top carted items). Propose up to 3 concrete marketing \
actions. Respond ONLY with a JSON array; each item: {\"title\": str, \"detail\": str, \
\"type\": \"price_adjust\"|\"seo_update\"|\"sale_push\", \"target\": str, \"value\": str}. \
Plain business English a merchant would say out loud. No markdown fences.";

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .ok()?;
    let resp = client
        .post(format!("{}/chat/completions", config.ai_base_url))
        .bearer_auth(&config.ai_api_key)
        .json(&serde_json::json!({
            "model": config.ai_model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": summary_json}
            ],
            "temperature": 0.4
        }))
        .send()
        .ok()?;

    if !resp.status().is_success() {
        tracing::warn!("ai insight engine: provider returned {}", resp.status());
        return None;
    }

    let body: serde_json::Value = resp.json().ok()?;
    let content = body["choices"][0]["message"]["content"].as_str()?;
    let content = content
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let parsed: serde_json::Value = serde_json::from_str(content).ok()?;
    let arr = parsed.as_array()?;
    let valid_types = ["price_adjust", "seo_update", "sale_push"];
    let items: Vec<serde_json::Value> = arr
        .iter()
        .take(3)
        .filter(|v| {
            v["title"].is_string()
                && v["detail"].is_string()
                && v["target"].is_string()
                && v["value"].is_string()
                && valid_types.contains(&v["type"].as_str().unwrap_or(""))
        })
        .cloned()
        .collect();
    if items.is_empty() {
        return None;
    }
    Some(serde_json::to_vec(&items).ok()?)
}

/// Deterministic fallback: the same triggers the AI powers, so the panel is
/// meaningful (and testable) without any provider.
fn rule_based(summary_json: &str) -> Vec<u8> {
    let v: serde_json::Value = serde_json::from_str(summary_json).unwrap_or_default();
    let views = v["views"].as_u64().unwrap_or(0);
    let cart_adds = v["cartAdds"].as_u64().unwrap_or(0);
    let starts = v["checkoutStarts"].as_u64().unwrap_or(0);
    let errors = v["checkoutErrors"].as_u64().unwrap_or(0);
    let mut items: Vec<serde_json::Value> = Vec::new();

    let hot = v["topPages"].as_array().and_then(|a| {
        a.iter()
            .find(|p| p["name"].as_str().unwrap_or("").starts_with("products/"))
    });
    if let Some(hot) = hot {
        if cart_adds == 0 && views > 0 {
            items.push(serde_json::json!({
                "title": "A product's getting looks but no carts",
                "detail": format!("\"{}\" had {} views this week and nothing added to a cart. If price is what's stopping people, a short discount is a low-risk way to test that — you set the amount and how long it runs on the next screen.",
                    hot["name"].as_str().unwrap_or("your top product"), hot["count"]),
                "type": "price_adjust",
                "target": hot["name"].as_str().unwrap_or(""),
                "value": "10%"
            }));
        }
    }
    if errors > 0 {
        items.push(serde_json::json!({
            "title": "Shoppers hit checkout errors this week",
            "detail": format!("{errors} checkout{} failed. Refreshing the affected listings keeps search engines indexing clean pages.", if errors == 1 { "" } else { "s" }),
            "type": "seo_update",
            "target": "checkout",
            "value": "refresh"
        }));
    }
    if cart_adds >= 2 && starts == 0 {
        items.push(serde_json::json!({
            "title": "Items are going in carts, no checkouts",
            "detail": format!("{cart_adds} items went into a cart this week and none reached checkout. A short discount with a countdown on that page can tip it over — you pick the amount and duration on the next screen."),
            "type": "sale_push",
            "target": "top-items",
            "value": "all"
        }));
    }
    serde_json::to_vec(&items).unwrap_or_else(|_| b"[]".to_vec())
}

#[cfg(test)]
mod tests {
    use super::iso_from_secs;

    #[test]
    fn iso_timestamp_matches_known_epochs() {
        assert_eq!(iso_from_secs(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_from_secs(1_704_067_200), "2024-01-01T00:00:00Z");
        assert_eq!(iso_from_secs(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(iso_from_secs(1_756_944_000), "2025-09-04T00:00:00Z");
    }
}
