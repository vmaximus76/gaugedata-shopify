use std::collections::HashSet;
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

use tiny_http::Request;

use crate::billing;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::models::{Event, Shop};
use crate::session_token;
use crate::shopify_client::ShopifyClient;

const PAYLOAD_LEN: usize = 40;
const PACKET_MAGIC: u32 = 0x4741_5547; // "GAUG", unchanged from the original wire format

// The legacy binary packet (PAYLOAD_LEN, encode_packet/handle_read) stays
// fixed at 40 bytes -- that's a wire-format contract with the storefront's
// old polling widget. Ingest itself can accept more: a full cart summary
// ("$54.00 3 items Winter Boots x2, Wool Scarf +1 more") doesn't fit in 40
// bytes, and the events table already stores arbitrary-length payloads
// (see ORDER_PLACED/DISCOUNT_CREATED). encode_packet truncates whatever's
// stored back down to PAYLOAD_LEN when serving the legacy widget, so a
// longer stored payload doesn't break it either way.
const INGEST_MAX_LEN: u64 = 256;

/// The web pixel and the theme-app-extension tracker can both report the
/// same page load (the pixel has no way to detect the tracker: it runs in
/// a sandbox without the page's localStorage). One page load must be one
/// PAGE_VIEW, so the first event for a (shop, browser, path) key wins and
/// the other source's copy inside this window is dropped. Browsers differ
/// by User-Agent, so two real shoppers on the same product at the same
/// moment still count separately; a keyed map entry just expires.
const PAGE_VIEW_DEDUP_WINDOW_MS: i64 = 15_000;

fn is_duplicate_page_view(shop_id: i64, path: &str, user_agent: Option<&str>, now: i64) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    type Seen = HashMap<(i64, String, String), i64>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();

    let ua = user_agent.unwrap_or("").chars().take(80).collect::<String>();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = seen.lock().unwrap();
    // Bound the map: entries older than the window are dead weight, and a
    // long-lived daemon seeing steady traffic would otherwise grow forever.
    if map.len() > 10_000 {
        map.retain(|_, t| now - *t < PAGE_VIEW_DEDUP_WINDOW_MS);
    }
    let key = (shop_id, ua, path.to_string());
    match map.get(&key) {
        Some(t) if now - *t < PAGE_VIEW_DEDUP_WINDOW_MS => true,
        _ => {
            map.insert(key, now);
            false
        }
    }
}

/// `POST /` -- ingests one telemetry event for the shop identified by the
/// `X-Gauge-Shop-Token` header. Replaces the old single-slot `dead_drop.bin`
/// overwrite with a real, shop-scoped `events` row.
pub fn handle_ingest(
    request: &mut Request,
    db: &Db,
    config: &Config,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_header(request, db)?;

    if !billing::is_ingest_allowed(&shop) {
        return Err(AppError::PaymentRequired(
            "grace period expired -- an active subscription is required to keep ingesting events"
                .into(),
        ));
    }

    // Device / browser context, captured before the body is consumed. We
    // intentionally do not read or store the visitor's IP address.
    let user_agent =
        header_value(request, "User-Agent").map(|s| s.chars().take(300).collect::<String>());

    let mut buffer = Vec::new();
    let _ = request
        .as_reader()
        .take(INGEST_MAX_LEN)
        .read_to_end(&mut buffer);

    // A cart-add's raw payload is just a variant id -- meaningless to a
    // merchant on its own. Swap in the cached product title when we have
    // one; when we don't (never-updated product, or a shop that installed
    // before this cache existed), fall through and store the id as-is, same
    // as always. (A newer tracker sends a full cart summary instead of a
    // bare id -- that won't match a numeric variant id here, so this is a
    // harmless no-op for those, not a special case.)
    let raw = String::from_utf8_lossy(&buffer);
    let raw = raw.trim_end_matches('\0');
    let final_payload: Vec<u8> = match resolve_cart_add_title(raw, shop.id, db) {
        Some(resolved) => resolved.into_bytes(),
        None => {
            // Not resolved -- either this isn't a cart-add, or it is one but
            // the title cache hasn't seen this variant yet. In the latter
            // case, kick off a one-off lookup in the background so the
            // *next* add-to-cart for this product resolves; never block this
            // shopper-facing request on an outbound Shopify API call.
            if let Some((_, variant_id)) = cart_add_variant(raw) {
                spawn_title_backfill(db.clone(), config.clone(), &shop, variant_id);
            }
            buffer.clone()
        }
    };

    // Pixel + tracker both report the same page load; keep only the first
    // copy per (shop, browser, path) inside the dedup window (module doc on
    // is_duplicate_page_view).
    let final_raw = String::from_utf8_lossy(&final_payload);
    let parsed = parse_event_payload(final_raw.trim_end_matches('\0'));
    if parsed.kind == "PAGE_VIEW"
        && is_duplicate_page_view(shop.id, &parsed.detail, user_agent.as_deref(), now_millis())
    {
        return Ok(b"ACK".to_vec());
    }

    db.insert_event_with_context(
        shop.id,
        &final_payload,
        true,
        now_millis(),
        user_agent.as_deref(),
    )?;

    // Best-effort: a metering hiccup shouldn't fail the merchant's ingest ack.
    billing::report_usage_if_needed(&shop, db, shopify);

    Ok(b"ACK".to_vec())
}

/// `GET /?token=...` -- returns the shop's most recent event, binary-encoded
/// exactly as before (magic/event_id/timestamp/payload/checksum, 64 bytes,
/// little-endian) so the existing client-side CRC32 verification in
/// `useBinaryObserver.js` keeps working unchanged.
///
/// The token travels as a query param rather than a header here because the
/// polling `fetch()` in `useBinaryObserver.js` is a plain cross-origin GET;
/// requiring a custom header on it would force a CORS preflight on every
/// poll for no real benefit over a query param at this trust level.
pub fn handle_read(request: &Request, db: &Db) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_query(request, db)?;

    let event = db.latest_event(shop.id)?.ok_or(AppError::NotFound)?;

    Ok(encode_packet(
        event.id as u64,
        event.received_at as u64,
        &event.payload,
    ))
}

/// `GET /app/telemetry` -- the embedded admin dashboard's equivalent of
/// `handle_read`, but authenticated via an App Bridge session token
/// (`Authorization: Bearer <jwt>`) instead of the storefront's tracking
/// token, since the dashboard runs inside Shopify Admin and has a real
/// merchant session to prove instead of an opaque write-only secret.
pub fn handle_app_read(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;

    let event = db.latest_event(shop.id)?.ok_or(AppError::NotFound)?;

    Ok(encode_packet(
        event.id as u64,
        event.received_at as u64,
        &event.payload,
    ))
}

/// `GET /storefront/config?shop=<domain>` -- the theme app extension's
/// bootstrap: resolves the shop's tracking token so the storefront tracker
/// doesn't need any liquid-rendered app data. The tracking token is
/// write-only and client-safe by design (§4.3 of SPEC.md), so exposing it
/// keyed by public shop domain leaks no privilege -- anyone can already send
/// events for a shop they control by installing the app themselves.
pub fn handle_storefront_config(
    query: &str,
    db: &Db,
    config: &Config,
) -> Result<Vec<u8>, AppError> {
    let shop_domain = crate::oauth::parse_query(query)
        .get("shop")
        .cloned()
        .ok_or_else(|| AppError::BadRequest("missing shop parameter".into()))?;

    if !shop_domain.ends_with(".myshopify.com") || shop_domain.contains('/') {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }

    let shop = db
        .find_shop_by_domain(&shop_domain)?
        .filter(|shop| shop.is_active)
        .ok_or(AppError::NotFound)?;

    // "Send a special": a live offer, if the merchant has one running and it
    // hasn't expired, rides along in the same bootstrap call the tracker
    // already makes -- no extra round trip for a banner most sessions won't
    // ever need.
    let offer = db
        .active_special_offer(shop.id, now_millis())
        .ok()
        .flatten();
    let offer_json = match offer {
        Some((headline, discount_text, expires_at, target_path, discount_code)) => {
            let target_field = target_path
                .map(|p| format!(",\"targetPath\":\"{}\"", json_escape(&p)))
                .unwrap_or_default();
            let code_field = discount_code
                .map(|c| format!(",\"code\":\"{}\"", json_escape(&c)))
                .unwrap_or_default();
            format!(
                ",\"offer\":{{\"headline\":\"{}\",\"discount\":\"{}\",\"expiresAt\":{}{}{}}}",
                json_escape(&headline),
                json_escape(&discount_text),
                expires_at,
                target_field,
                code_field
            )
        }
        None => String::new(),
    };

    Ok(format!(
        "{{\"token\":\"{}\",\"endpoint\":\"{}\"{}}}",
        shop.tracking_token, config.app_url, offer_json
    )
    .into_bytes())
}

/// `GET /app/discount` -- the dashboard's at-a-glance read of whatever
/// "Live Discount" special is currently running, for the Now screen's
/// summary card. Reuses the exact same `special_offers` row the storefront
/// banner reads from `/storefront/config` -- one source of truth, two
/// audiences (shopper-facing banner, merchant-facing dashboard).
pub fn handle_app_discount(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let offer = db.active_special_offer(shop.id, now_millis()).ok().flatten();

    match offer {
        Some((headline, discount_text, expires_at, target_path, _discount_code)) => {
            let target_field = target_path
                .map(|p| format!(",\"targetPath\":\"{}\"", json_escape(&p)))
                .unwrap_or_else(|| ",\"targetPath\":null".to_string());
            Ok(format!(
                "{{\"active\":true,\"headline\":\"{}\",\"discount\":\"{}\",\"expiresAt\":{}{}}}",
                json_escape(&headline),
                json_escape(&discount_text),
                expires_at,
                target_field
            )
            .into_bytes())
        }
        None => Ok(b"{\"active\":false}".to_vec()),
    }
}

/// `GET /app/installed` -- the dashboard's first call on load. A valid
/// session token proves a real Shopify admin session for `shop`; this says
/// whether we've actually completed OAuth for that shop yet. When it hasn't,
/// the dashboard bounces the top-level window to `/auth/install` to start
/// the grant. Returns 200 either way (an invalid token -> the usual 401,
/// which the dashboard treats as "not in an embedded context, do nothing").
pub fn handle_app_installed(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let auth = header_value(request, "Authorization")
        .ok_or_else(|| AppError::Unauthorized("missing authorization header".into()))?;
    let token = auth
        .strip_prefix("Bearer ")
        .ok_or_else(|| AppError::Unauthorized("expected a Bearer session token".into()))?;
    let shop_domain = session_token::verify_session_token(token, config)?;

    let installed = db
        .find_shop_by_domain(&shop_domain)?
        .map(|s| s.is_active && !s.access_token.is_empty())
        .unwrap_or(false);

    Ok(format!(
        "{{\"installed\":{installed},\"shop\":\"{}\"}}",
        json_escape(&shop_domain)
    )
    .into_bytes())
}

const SHOP_PRIMARY_DOMAIN_QUERY: &str = r#"
  query ShopPrimaryDomain {
    shop { primaryDomain { host } }
  }
"#;

/// `GET /app/shop` -- the merchant's real, public-facing storefront domain
/// (their custom domain if they set one, otherwise their `.myshopify.com`
/// handle), for anything the dashboard needs to build a real link with --
/// the Visibility page's "check yourself on Google" search, for one.
/// Falls back to the stored `.myshopify.com` handle if the live API call
/// fails for any reason, so this endpoint never hard-fails on a merchant.
pub fn handle_app_shop(
    request: &Request,
    db: &Db,
    config: &Config,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    let access_token = crate::token::valid_for(db, config, shopify, shop.id)
        .unwrap_or_else(|_| shop.access_token.clone());

    let domain = shopify
        .graphql(&shop.shop_domain, &access_token, SHOP_PRIMARY_DOMAIN_QUERY, serde_json::json!({}))
        .ok()
        .and_then(|resp| resp["data"]["shop"]["primaryDomain"]["host"].as_str().map(str::to_string))
        .unwrap_or_else(|| shop.shop_domain.clone());

    Ok(format!("{{\"domain\":\"{}\"}}", json_escape(&domain)).into_bytes())
}

/// `GET /app/events?limit=` -- the dashboard's activity history: the most
/// recent events (newest first) as JSON, session-token authenticated. The
/// dashboard hydrates from this on load so a refresh doesn't wipe the
/// Recent Activity feed, and merges new events in on each poll.
pub fn handle_app_events(request: &Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;

    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let get = |k: &str| {
        query
            .split('&')
            .find_map(|p| p.strip_prefix(&format!("{k}=")))
    };
    let limit = get("limit")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let before_id = get("before").and_then(|v| v.parse::<i64>().ok());
    let kind = get("kind").map(str::to_string);

    // Full-history paging: `before=<id>` returns the page older than that
    // event; `kind=PAGE_VIEW` filters. Events are never deleted, so the
    // merchant can always drill all the way back.
        let events = match (before_id, kind.as_deref()) {
        (Some(before), Some(k)) => db.events_before_filtered(shop.id, before, k, limit)?,
        (Some(before), None) => db.events_before(shop.id, before, limit)?,
        (None, Some(k)) => db.recent_events_filtered(shop.id, k, limit)?,
        (None, None) => db.recent_events_activity(shop.id, limit)?,
    };

    // Your own actions (discounts you created) are not visitors. They already
    // live in the Real-Time Action audit log; keep them out of the live feed
    // so it only ever shows what shoppers did.
    let events: Vec<_> = match kind.as_deref() {
        Some(_) => events,
        None => events
            .into_iter()
            .filter(|e| {
                let raw = String::from_utf8_lossy(&e.payload);
                parse_event_payload(raw.trim_end_matches('\0')).kind != "DISCOUNT_CREATED"
            })
            .collect(),
    };
    // Each event is expanded into the fields the activity feed shows, so the
    // dashboard never has to parse the packed payload itself.
    let items: Vec<serde_json::Value> = events
        .iter()
        .map(|e| {
            let raw = String::from_utf8_lossy(&e.payload).trim_end_matches('\0').to_string();
            let parsed = parse_event_payload(&raw);
            let (device, browser) = e
                .user_agent
                .as_deref()
                .map(describe_user_agent)
                .unwrap_or_default();
            serde_json::json!({
                "id": e.id,
                "payload": raw,          // kept for the CSV export path
                "receivedAt": e.received_at,
                "kind": parsed.kind,
                "detail": parsed.detail,
                "visitor": parsed.visitor,
                "source": parsed.source,
                "device": if device.is_empty() { serde_json::Value::Null } else { device.into() },
                "browser": if browser.is_empty() { serde_json::Value::Null } else { browser.into() },
            })
        })
        .collect();

    serde_json::to_vec(&items).map_err(|e| AppError::Internal(e.to_string()))
}

/// Locates the `CART_ADD:<variant_id>` body segment in a raw wire payload
/// (same `[visitorId|]KIND:detail[|sourceTag]` shape `parse_event_payload`
/// reads) and returns its segment index and parsed variant id, if the
/// payload is a cart-add with a numeric detail at all.
fn cart_add_variant(raw: &str) -> Option<(usize, i64)> {
    let segs: Vec<&str> = raw.split('|').collect();
    let body_idx = if segs.len() > 1 && !segs[0].contains(':') { 1 } else { 0 };
    let body = *segs.get(body_idx)?;
    let (kind, detail) = body.split_once(':')?;
    if kind != "CART_ADD" {
        return None;
    }
    detail.trim().parse::<i64>().ok().map(|id| (body_idx, id))
}

/// If `raw` is a cart-add with a variant id we already have a cached title
/// for, returns the same payload with the id swapped for that title.
/// `None` covers every other case (not a cart-add, unparseable id, or a
/// cache miss) -- callers keep the original payload unchanged.
fn resolve_cart_add_title(raw: &str, shop_id: i64, db: &Db) -> Option<String> {
    let (body_idx, variant_id) = cart_add_variant(raw)?;
    let title = db.product_title(shop_id, variant_id).ok().flatten()?;

    let mut out_segs: Vec<String> = raw.split('|').map(|s| s.to_string()).collect();
    out_segs[body_idx] = format!("CART_ADD:{title}");
    Some(out_segs.join("|"))
}

/// Best-effort, off the request path entirely: a single GraphQL lookup to
/// resolve a variant id we don't have cached yet, so the *next* cart-add for
/// this product shows a name instead of a bare id. Fire-and-forget -- a
/// shopper's own request must never wait on an outbound Shopify API call,
/// and a failure here just means the cache stays empty until the next try.
fn spawn_title_backfill(db: Db, config: Config, shop: &Shop, variant_id: i64) {
    let shop_id = shop.id;
    let shop_domain = shop.shop_domain.clone();

    std::thread::spawn(move || {
        const QUERY: &str = r#"
            query ProductTitleByVariant($id: ID!) {
              productVariant(id: $id) {
                product { title }
              }
            }
        "#;
        let variables = serde_json::json!({ "id": format!("gid://shopify/ProductVariant/{variant_id}") });

        let client = ShopifyClient::new();
        let access_token = match crate::token::valid_for(&db, &config, &client, shop_id) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(%shop_domain, variant_id, error = %e, "product title backfill: no valid token");
                return;
            }
        };
        let response = match client.graphql(&shop_domain, &access_token, QUERY, variables) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(%shop_domain, variant_id, error = %e, "product title backfill lookup failed");
                return;
            }
        };

        let title = response["data"]["productVariant"]["product"]["title"].as_str();
        match title {
            Some(title) => {
                if let Err(e) = db.upsert_product_title(shop_id, variant_id, title, now_millis()) {
                    tracing::warn!(%shop_domain, variant_id, error = %e, "failed to cache backfilled product title");
                }
            }
            None => {
                tracing::info!(%shop_domain, variant_id, "product title backfill: variant not found (deleted product?)");
            }
        }
    });
}

struct ParsedEvent {
    kind: String,
    detail: String,
    visitor: Option<String>,
    source: Option<String>,
}

/// Unpacks `[visitorId|]KIND:detail[|sourceTag]`. The visitor id is the
/// leading segment with no colon; the source tag is a trailing colon-less
/// segment (`se`/`so`/`li`/`di`, or legacy single letters).
fn parse_event_payload(raw: &str) -> ParsedEvent {
    let mut segs: Vec<&str> = raw.split('|').collect();

    let visitor = if segs.len() > 1 && !segs[0].contains(':') {
        Some(segs.remove(0).to_string())
    } else {
        None
    };

    let source = if segs.len() > 1 && !segs.last().map(|s| s.contains(':')).unwrap_or(true) {
        let tag = segs.pop().unwrap();
        Some(
            match tag {
                "se" | "s" => "Search",
                "so" => "Social",
                "li" | "l" => "Link",
                "di" | "d" => "Direct",
                other => other,
            }
            .to_string(),
        )
    } else {
        None
    };

    let body = segs.join("|");
    let (kind, detail) = body.split_once(':').unwrap_or((body.as_str(), ""));
    ParsedEvent {
        kind: kind.to_string(),
        detail: detail.to_string(),
        visitor,
        source,
    }
}

/// `GET /app/summary` -- the weekly plain-English report backing the
/// dashboard's "This Week" card: totals by event kind, top viewed pages,
/// top added-to-cart items, and the raw recent events for CSV/PDF export.
/// Aggregated in-process from the last 7 days of events (bounded scan).
pub fn handle_app_summary(
    request: &Request,
    db: &Db,
    config: &Config,
) -> Result<Vec<u8>, AppError> {
    let shop = authenticate_session_token(request, db, config)?;
    Ok(weekly_summary(&shop, db)?.into_bytes())
}

/// Shared by the dashboard's summary card and the AI insight engine.
pub(crate) fn weekly_summary(shop: &Shop, db: &Db) -> Result<String, AppError> {
    // Fetch extra headroom: PERF samples (one per page load) share this
    // window now and are filtered out of the tallies below.
    let events = db.recent_events(shop.id, 4000)?;
    let week_ago = now_millis() - 7 * 24 * 60 * 60 * 1000;
    let week: Vec<&Event> = events
        .iter()
        .filter(|e| e.received_at >= week_ago)
        .collect();

    let mut views = 0u64;
    let mut cart_adds = 0u64;
    let mut checkout_starts = 0u64;
    let mut checkout_errors = 0u64;
    let mut searches = 0u64;
    let mut collections = 0u64;
    // Distinct people, not raw hits -- the dashboard's Today tiles and the
    // live gauge already dedupe by visitor id, so the weekly card has to
    // match or "52 visitors this week" reads as a lie next to "3 today".
    let mut visitor_ids: HashSet<String> = HashSet::new();
    // path / item id -> count, kept simple: a Vec since buckets are small.
    let mut pages: Vec<(String, u64)> = Vec::new();
    let mut items: Vec<(String, u64)> = Vec::new();
    let mut search_terms: Vec<(String, u64)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();

    for e in &week {
        let raw = String::from_utf8_lossy(&e.payload);
        let raw = raw.trim_end_matches('\0');
        let parsed = parse_event_payload(raw);
        let detail = parsed.detail.as_str();
        // PERF samples feed the speed gauge (computed separately below), not
        // the activity feed / weekly tallies.
        if parsed.kind == "PERF" {
            continue;
        }
        if let Some(v) = &parsed.visitor {
            if !v.is_empty() {
                visitor_ids.insert(v.clone());
            }
        }
        match parsed.kind.as_str() {
            "PAGE_VIEW" => {
                views += 1;
                bump(&mut pages, detail.to_string());
            }
            "CART_ADD" => {
                cart_adds += 1;
                bump(&mut items, detail.to_string());
            }
            "SEARCH" => {
                searches += 1;
                bump(&mut search_terms, detail.to_string());
            }
            "COLLECT" => collections += 1,
            "CHECKOUT_START" => checkout_starts += 1,
            "CHECKOUT_ERROR" => checkout_errors += 1,
            _ => {}
        }
        let body = if detail.is_empty() {
            parsed.kind.clone()
        } else {
            format!("{}:{}", parsed.kind, detail)
        };
        lines.push(format!(
            "{{\"payload\":\"{}\",\"receivedAt\":{}}}",
            body.replace('\\', "\\\\").replace('"', "\\\""),
            e.received_at
        ));
    }

    pages.sort_by(|a, b| b.1.cmp(&a.1));
    items.sort_by(|a, b| b.1.cmp(&a.1));
    search_terms.sort_by(|a, b| b.1.cmp(&a.1));

    let top = |list: &[(String, u64)]| -> String {
        list.iter()
            .take(5)
            .map(|(k, v)| format!("{{\"name\":\"{}\",\"count\":{}}}", k, v))
            .collect::<Vec<_>>()
            .join(",")
    };

    // Fall back to the raw view count only when nothing carried a visitor id
    // (older tracker, or a shop mid-upgrade) so the number is never 0 while
    // views are non-zero.
    let visitors = if visitor_ids.is_empty() { views } else { visitor_ids.len() as u64 };

    // Real page-load speed: the median of PERF samples (one per storefront
    // page load) from the last ~40 loads, and from today. `events` is
    // newest-first. Median, not mean -- one slow load shouldn't move it much.
    let day_start = now_millis() - now_millis().rem_euclid(24 * 60 * 60 * 1000);
    let mut perf_recent: Vec<u64> = Vec::new();
    let mut perf_today: Vec<u64> = Vec::new();
    for e in &events {
        let raw = String::from_utf8_lossy(&e.payload);
        let p = parse_event_payload(raw.trim_end_matches('\0'));
        if p.kind != "PERF" {
            continue;
        }
        if let Ok(ms) = p.detail.parse::<u64>() {
            if perf_recent.len() < 40 {
                perf_recent.push(ms);
            }
            if e.received_at >= day_start {
                perf_today.push(ms);
            }
        }
    }
    let median = |v: &mut Vec<u64>| -> u64 {
        if v.is_empty() {
            return 0;
        }
        v.sort_unstable();
        v[v.len() / 2]
    };
    let speed_ms = median(&mut perf_recent);
    let speed_today_ms = median(&mut perf_today);

    Ok(format!(
        "{{\"since\":{week_ago},\"visitors\":{visitors},\"views\":{views},\"speedMs\":{speed_ms},\"speedTodayMs\":{speed_today_ms},\"cartAdds\":{cart_adds},\"checkoutStarts\":{checkout_starts},\"checkoutErrors\":{checkout_errors},\"searches\":{searches},\"collections\":{collections},\"topPages\":[{}],\"topItems\":[{}],\"topSearches\":[{}],\"events\":[{}]}}",
        top(&pages),
        top(&items),
        top(&search_terms),
        lines.join(",")
    ))
}

fn bump(list: &mut Vec<(String, u64)>, key: String) {
    if key.is_empty() {
        return;
    }
    if let Some(entry) = list.iter_mut().find(|(k, _)| k == &key) {
        entry.1 += 1;
    } else {
        list.push((key, 1));
    }
}

/// `POST /waitlist` -- launch-list signup. Public, stores just the email.
pub fn handle_waitlist(request: &mut Request, db: &Db) -> Result<Vec<u8>, AppError> {
    let mut body = String::new();
    let _ = request.as_reader().read_to_string(&mut body);
    // Tiny inline extraction: {"email":"..."} -- avoids a JSON dep dance.
    let email = body
        .split("\"email\":\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("")
        .to_string();
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 200 {
        return Err(AppError::BadRequest("invalid email".into()));
    }
    db.add_waitlist_email(&email)?;
    Ok(format!("{{\"ok\":true,\"position\":{}}}", db.waitlist_count()?).into_bytes())
}

/// `GET /admin/waitlist?token=...` -- plain-text dump of every waitlist
/// signup, newest first, for manually spot-checking that the landing page
/// forms are actually reaching the database. Not a real admin surface: one
/// shared-secret query param, checked against `ADMIN_TOKEN`. 404s (rather
/// than 401/403) when the token is missing or wrong, so the endpoint's mere
/// existence isn't advertised to anyone probing without the secret.
pub fn handle_admin_waitlist(request: &Request, config: &Config, db: &Db) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");

    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }

    let rows = db.list_waitlist_emails()?;
    let mut out = format!("{} signups\n\n", rows.len());
    for (email, created_at_millis) in rows {
        out.push_str(&format!("{email}\t{created_at_millis}\n"));
    }
    Ok(out.into_bytes())
}

/// `GET /admin/reset-shop?shop=<domain>&token=...` -- completely wipes a
/// shop: the row itself plus everything that cascades from it (events,
/// Scout alerts, settings, product-title cache, audit log, special
/// offers). The exact same deletion `shop/redact` performs, just triggered
/// manually instead of by a Shopify webhook. A true clean slate, not a
/// partial trim -- the shop needs to reinstall afterward to get a fresh
/// row with a valid access token again. Same shared-secret / 404-on-
/// mismatch pattern as `handle_admin_waitlist`; a manual dev tool, not a
/// merchant-facing endpoint.
pub fn handle_admin_reset_shop(request: &Request, config: &Config, db: &Db) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");

    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }

    let domain = params.get("shop").ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let deleted = db.delete_shop_by_domain(domain)?;

    Ok(format!("deleted {deleted} shop row(s) (and everything cascading from it) for {domain}\n").into_bytes())
}

/// `GET /admin/clear-activity?shop=<domain>&token=...` -- wipes a shop's
/// recorded storefront activity and leaves everything else standing.
///
/// This exists because `/admin/reset-shop` is too blunt for the common case:
/// clearing stale demo traffic before a screenshot or a review shouldn't cost
/// the install, the tokens, or an active subscription. Admin-token gated,
/// 404 on mismatch, like the others.
pub fn handle_admin_clear_activity(
    request: &Request,
    config: &Config,
    db: &Db,
) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");

    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }

    let domain = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let shop = db.find_shop_by_domain(domain)?.ok_or(AppError::NotFound)?;
    let deleted = db.clear_shop_activity(shop.id)?;

    tracing::info!(shop_domain = %domain, deleted, "admin: cleared storefront activity");
    Ok(format!(
        "cleared {deleted} activity event(s) for {domain}; install, tokens, settings and subscription untouched\n"
    )
    .into_bytes())
}

/// `GET /admin/activate-pixel?shop=<domain>&token=...` -- runs the
/// `webPixelCreate` call for an already-installed shop, so the
/// gaugedata-orders pixel can be turned on without a full reinstall.
/// Admin-token gated, 404 on mismatch, like the others.
pub fn handle_admin_activate_pixel(
    request: &Request,
    config: &Config,
    db: &Db,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");

    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }

    let domain = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let shop = db.find_shop_by_domain(domain)?.ok_or(AppError::NotFound)?;

    let access_token = crate::token::valid_for(db, config, shopify, shop.id)?;
    let result = crate::order_pixel::try_activate_order_pixel(&shop.shop_domain, &access_token, shopify);

    let out = match result {
        Ok(id) if id.is_empty() => {
            serde_json::json!({ "ok": true, "note": "pixel was already active for this shop" })
        }
        Ok(id) => serde_json::json!({ "ok": true, "web_pixel_id": id }),
        Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
    };
    serde_json::to_vec_pretty(&out).map_err(|e| AppError::Internal(e.to_string()))
}

const ALL_DISCOUNTS_QUERY: &str = r#"
  query ScoutAllDiscounts($cursor: String) {
    discountNodes(first: 50, after: $cursor) {
      pageInfo { hasNextPage endCursor }
      edges { node { id discount { __typename ... on DiscountAutomaticBasic { title } ... on DiscountCodeBasic { title } } } }
    }
  }
"#;

const DISCOUNT_AUTOMATIC_DELETE: &str = r#"
  mutation D($id: ID!) { discountAutomaticDelete(id: $id) { deletedAutomaticDiscountId userErrors { message } } }
"#;
const DISCOUNT_CODE_DELETE: &str = r#"
  mutation D($id: ID!) { discountCodeDelete(id: $id) { deletedCodeDiscountId userErrors { message } } }
"#;

/// `GET /admin/purge-discounts?shop=<domain>&token=...` -- lists (and, with
/// `&delete=1`, deletes) every automatic and code discount on the shop.
/// A cleanup for orphaned "Send a special" discounts left live by an
/// earlier bug where Stop reported success without actually deleting.
/// Admin-token gated, 404 on mismatch.
pub fn handle_admin_purge_discounts(
    request: &Request,
    config: &Config,
    db: &Db,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");
    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }
    let do_delete = params.get("delete").map(String::as_str) == Some("1");

    let domain = params.get("shop").ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let shop = db.find_shop_by_domain(domain)?.ok_or(AppError::NotFound)?;
    let access_token = crate::token::valid_for(db, config, shopify, shop.id)?;

    let mut cursor: Option<String> = None;
    let mut found: Vec<serde_json::Value> = Vec::new();
    let mut deleted = 0u32;
    let mut errors: Vec<String> = Vec::new();

    loop {
        let page = shopify
            .graphql(&shop.shop_domain, &access_token, ALL_DISCOUNTS_QUERY, serde_json::json!({ "cursor": cursor }))
            .map_err(|e| AppError::Internal(format!("discount list failed: {e}")))?;
        let edges = page["data"]["discountNodes"]["edges"].as_array().cloned().unwrap_or_default();
        for e in &edges {
            let id = e["node"]["id"].as_str().unwrap_or("").to_string();
            let ty = e["node"]["discount"]["__typename"].as_str().unwrap_or("");
            let title = e["node"]["discount"]["title"].as_str().unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            found.push(serde_json::json!({ "id": id, "type": ty, "title": title }));
            if do_delete {
                let (mutation, path) = if ty.contains("Code") {
                    (DISCOUNT_CODE_DELETE, "discountCodeDelete")
                } else {
                    (DISCOUNT_AUTOMATIC_DELETE, "discountAutomaticDelete")
                };
                match shopify.graphql(&shop.shop_domain, &access_token, mutation, serde_json::json!({ "id": id })) {
                    Ok(r) => {
                        let ue = r["data"][path]["userErrors"].as_array().cloned().unwrap_or_default();
                        if ue.is_empty() {
                            deleted += 1;
                        } else {
                            errors.push(format!("{title}: {ue:?}"));
                        }
                    }
                    Err(e) => errors.push(format!("{title}: {e}")),
                }
            }
        }
        let pi = &page["data"]["discountNodes"]["pageInfo"];
        if pi["hasNextPage"].as_bool().unwrap_or(false) {
            cursor = pi["endCursor"].as_str().map(str::to_string);
        } else {
            break;
        }
    }

    let out = serde_json::json!({
        "shop": shop.shop_domain,
        "delete_mode": do_delete,
        "discounts_found": found,
        "deleted": deleted,
        "errors": errors,
    });
    serde_json::to_vec_pretty(&out).map_err(|e| AppError::Internal(e.to_string()))
}

/// `GET /admin/diag?shop=<domain>&token=...` -- makes one trivial Admin API
/// call with the shop's stored access token and returns Shopify's raw
/// response (or the full error body). The point is to see *exactly* what
/// Shopify says when the daemon's calls fail, instead of a bare status code
/// buried in the logs. Reports the granted scope list and a masked token
/// fingerprint too. Admin-token gated, 404 on mismatch, like the others.
pub fn handle_admin_diag(
    request: &Request,
    config: &Config,
    db: &Db,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = crate::oauth::parse_query(query);
    let supplied = params.get("token").map(String::as_str).unwrap_or("");

    let matches = config
        .admin_token
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && supplied == expected);
    if !matches {
        return Err(AppError::NotFound);
    }

    let domain = params
        .get("shop")
        .ok_or_else(|| AppError::BadRequest("missing shop".into()))?;
    let shop = db.find_shop_by_domain(domain)?.ok_or(AppError::NotFound)?;

    let tok = &shop.access_token;
    let fingerprint = if tok.len() >= 12 {
        format!("{}...{} (len {})", &tok[..6], &tok[tok.len() - 4..], tok.len())
    } else {
        format!("<short/empty, len {}>", tok.len())
    };

    let call = shopify.graphql(
        &shop.shop_domain,
        &shop.access_token,
        "query { shop { name currencyCode myshopifyDomain } }",
        serde_json::json!({}),
    );

    let result = match call {
        Ok(v) => serde_json::json!({ "ok": true, "response": v }),
        Err(e) => serde_json::json!({
            "ok": false,
            "status": e.status,
            "shopify_said": e.body,
        }),
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let token_kind = match shop.token_expires_at {
        None => "non-expiring (legacy)".to_string(),
        Some(exp) => format!(
            "expiring, {} in {}s (refresh token {})",
            if exp > now { "expires" } else { "EXPIRED" },
            exp - now,
            if shop.refresh_token.as_deref().is_some_and(|t| !t.is_empty()) {
                "on file"
            } else {
                "MISSING"
            }
        ),
    };

    let out = serde_json::json!({
        "shop": shop.shop_domain,
        "api_key_in_use": config.shopify_api_key,
        "granted_scopes": shop.scopes,
        "requested_scopes": config.scopes,
        "app_url": config.app_url,
        "token_fingerprint": fingerprint,
        "token_kind": token_kind,
        "test_call": result,
    });

    serde_json::to_vec_pretty(&out).map_err(|e| AppError::Internal(e.to_string()))
}

fn encode_packet(event_id: u64, timestamp: u64, payload: &[u8]) -> Vec<u8> {
    let mut padded = [0u8; PAYLOAD_LEN];
    let len = payload.len().min(PAYLOAD_LEN);
    padded[..len].copy_from_slice(&payload[..len]);
    let checksum = crc32fast::hash(&padded);

    let mut out = Vec::with_capacity(4 + 8 + 8 + PAYLOAD_LEN + 4);
    out.extend_from_slice(&PACKET_MAGIC.to_le_bytes());
    out.extend_from_slice(&event_id.to_le_bytes());
    out.extend_from_slice(&timestamp.to_le_bytes());
    out.extend_from_slice(&padded);
    out.extend_from_slice(&checksum.to_le_bytes());
    out
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_millis() as i64
}

/// Escapes a merchant-authored string for embedding in a hand-built JSON
/// literal (this file avoids a serde round-trip for small, fixed-shape
/// bodies -- see `weekly_summary`'s payload escaping for the same pattern).
pub(crate) fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn header_value(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.to_string())
}

/// Coarse device + browser from a User-Agent string, for the activity feed.
/// Deliberately tiny -- a full UA parser is overkill for "Mobile · Chrome".
pub(crate) fn describe_user_agent(ua: &str) -> (String, String) {
    let l = ua.to_lowercase();
    let device = if l.contains("ipad") || (l.contains("android") && !l.contains("mobile")) {
        "Tablet"
    } else if l.contains("mobi") || l.contains("iphone") || l.contains("android") {
        "Mobile"
    } else {
        "Desktop"
    };
    let browser = if l.contains("edg/") {
        "Edge"
    } else if l.contains("chrome/") && !l.contains("chromium") {
        "Chrome"
    } else if l.contains("firefox/") {
        "Firefox"
    } else if l.contains("safari/") && !l.contains("chrome") {
        "Safari"
    } else {
        "Browser"
    };
    (device.to_string(), browser.to_string())
}

fn authenticate_header(request: &Request, db: &Db) -> Result<Shop, AppError> {
    let token = request
        .headers()
        .iter()
        .find(|h| {
            h.field
                .to_string()
                .eq_ignore_ascii_case("X-Gauge-Shop-Token")
        })
        .map(|h| h.value.to_string())
        .ok_or_else(|| AppError::Unauthorized("missing shop token".into()))?;

    lookup_active_shop(db, &token)
}

fn authenticate_query(request: &Request, db: &Db) -> Result<Shop, AppError> {
    let token = request
        .url()
        .split_once('?')
        .and_then(|(_, query)| {
            query.split('&').find_map(|pair| {
                let mut parts = pair.splitn(2, '=');
                if parts.next()? == "token" {
                    parts.next().map(str::to_string)
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| AppError::Unauthorized("missing token query parameter".into()))?;

    lookup_active_shop(db, &token)
}

fn lookup_active_shop(db: &Db, token: &str) -> Result<Shop, AppError> {
    db.find_shop_by_tracking_token(token)?
        .filter(|shop| shop.is_active)
        .ok_or_else(|| AppError::Unauthorized("unknown or inactive shop token".into()))
}

/// `pub(crate)` so other `/app/*` handlers (e.g. products.rs) that need the
/// same "prove this is a real embedded-admin session" check can reuse it
/// instead of re-implementing session-token verification.
pub(crate) fn authenticate_session_token(
    request: &Request,
    db: &Db,
    config: &Config,
) -> Result<Shop, AppError> {
    let auth_header = request
        .headers()
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case("Authorization"))
        .map(|h| h.value.to_string())
        .ok_or_else(|| AppError::Unauthorized("missing authorization header".into()))?;

    let token = auth_header
        .strip_prefix("Bearer ")
        .ok_or_else(|| AppError::Unauthorized("expected a Bearer session token".into()))?;

    let shop_domain = session_token::verify_session_token(token, config)?;

    db.find_shop_by_domain(&shop_domain)?
        .filter(|shop| shop.is_active)
        .ok_or_else(|| AppError::Unauthorized("unknown or inactive shop".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storefront_config_returns_token_for_active_shop_only() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("active-shop.myshopify.com", "access", "read_products", 1)
            .unwrap();

        // Config::load() reads env with safe localhost defaults; in tests we
        // only care about the token, so the endpoint value doesn't matter.
        let config = Config::load();

        let ok = String::from_utf8(
            handle_storefront_config("shop=active-shop.myshopify.com", &db, &config).unwrap(),
        )
        .unwrap();
        assert!(ok.contains(&shop.tracking_token), "token returned: {ok}");

        assert!(handle_storefront_config("shop=missing.myshopify.com", &db, &config).is_err());
        assert!(handle_storefront_config("shop=evil.example.com", &db, &config).is_err());
        assert!(handle_storefront_config("", &db, &config).is_err());
    }

    #[test]
    fn cart_add_variant_finds_the_id_regardless_of_visitor_or_source_prefix_suffix() {
        assert_eq!(cart_add_variant("CART_ADD:493822"), Some((0, 493822)));
        assert_eq!(cart_add_variant("visitor123|CART_ADD:493822"), Some((1, 493822)));
        assert_eq!(cart_add_variant("CART_ADD:493822|se"), Some((0, 493822)));
        assert_eq!(
            cart_add_variant("visitor123|CART_ADD:493822|se"),
            Some((1, 493822))
        );
        assert_eq!(cart_add_variant("PAGE_VIEW:/products/x"), None);
        assert_eq!(cart_add_variant("CART_ADD:not-a-number"), None);
    }

    #[test]
    fn resolve_cart_add_title_swaps_id_for_title_and_keeps_other_segments() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("cart-shop.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        db.upsert_product_title(shop.id, 493822, "Winter Boots", 100)
            .unwrap();

        assert_eq!(
            resolve_cart_add_title("CART_ADD:493822", shop.id, &db).as_deref(),
            Some("CART_ADD:Winter Boots")
        );
        assert_eq!(
            resolve_cart_add_title("visitor123|CART_ADD:493822|se", shop.id, &db).as_deref(),
            Some("visitor123|CART_ADD:Winter Boots|se"),
            "visitor prefix and source suffix must survive untouched"
        );
        assert_eq!(
            resolve_cart_add_title("CART_ADD:999999", shop.id, &db),
            None,
            "an uncached variant id falls back to None (caller keeps the raw id)"
        );
        assert_eq!(resolve_cart_add_title("PAGE_VIEW:/x", shop.id, &db), None);
    }

    #[test]
    fn weekly_summary_counts_distinct_visitors_not_raw_page_views() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("wk.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        let now = crate::telemetry::now_millis();

        // Two browsers, six page views between them.
        for path in ["/", "/products/a", "/products/b"] {
            db.insert_event(shop.id, format!("vidA|PAGE_VIEW:{path}|di").as_bytes(), true, now)
                .unwrap();
        }
        for path in ["/", "/collections/all", "/products/a"] {
            db.insert_event(shop.id, format!("vidB|PAGE_VIEW:{path}|se").as_bytes(), true, now)
                .unwrap();
        }

        let json = weekly_summary(&shop, &db).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["views"].as_u64(), Some(6), "raw page-view count is unchanged");
        assert_eq!(v["visitors"].as_u64(), Some(2), "two distinct browser ids");
    }

    #[test]
    fn weekly_summary_reports_median_page_speed_and_hides_perf_from_activity() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("spd.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        let now = crate::telemetry::now_millis();

        db.insert_event(shop.id, b"v1|PAGE_VIEW:/|di", true, now).unwrap();
        for ms in ["900", "1200", "1500", "8000"] {
            db.insert_event(shop.id, format!("v1|PERF:{ms}").as_bytes(), true, now)
                .unwrap();
        }

        let v: serde_json::Value =
            serde_json::from_str(&weekly_summary(&shop, &db).unwrap()).unwrap();
        // Median of [900,1200,1500,8000] -> the upper-middle element, 1500.
        assert_eq!(v["speedMs"].as_u64(), Some(1500));
        assert_eq!(v["views"].as_u64(), Some(1), "PERF isn't a page view");
        // PERF must not leak into the feed the merchant sees.
        assert!(!v["events"].to_string().contains("PERF"));

        // And the activity endpoint's query filters them out too.
        let activity = db.recent_events_activity(shop.id, 50).unwrap();
        assert!(activity.iter().all(|e| !String::from_utf8_lossy(&e.payload).contains("PERF")));
        assert_eq!(activity.len(), 1);
    }

    #[test]
    fn weekly_summary_visitors_falls_back_to_views_without_ids() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("old.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        let now = crate::telemetry::now_millis();
        // Legacy tracker: no leading visitor-id segment.
        db.insert_event(shop.id, b"PAGE_VIEW:/", true, now).unwrap();
        db.insert_event(shop.id, b"PAGE_VIEW:/products/a", true, now).unwrap();

        let v: serde_json::Value =
            serde_json::from_str(&weekly_summary(&shop, &db).unwrap()).unwrap();
        assert_eq!(v["visitors"].as_u64(), Some(2));
    }

    #[test]
    fn encoded_packet_checksum_matches_client_side_recomputation() {
        let mut payload = [0u8; PAYLOAD_LEN];
        payload[..18].copy_from_slice(b"CART_ADD:SKU_90210");
        let packet = encode_packet(7, 123456, &payload);

        assert_eq!(packet.len(), 64);
        assert_eq!(&packet[0..4], &PACKET_MAGIC.to_le_bytes());
        assert_eq!(&packet[4..12], &7u64.to_le_bytes());
        assert_eq!(&packet[12..20], &123456u64.to_le_bytes());

        let stored_payload = &packet[20..60];
        let stored_checksum = u32::from_le_bytes(packet[60..64].try_into().unwrap());
        assert_eq!(stored_checksum, crc32fast::hash(stored_payload));
    }
}
