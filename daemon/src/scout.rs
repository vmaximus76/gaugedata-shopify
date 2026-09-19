//! Live Scout autonomy — the upkeep Scout does on its own, and the finders
//! that surface things for the merchant to look at.
//!
//! `run_autonomy` is called on the dashboard's ~11-minute insights
//! heartbeat. It is entirely best-effort: every task is wrapped so a
//! Shopify hiccup logs a warning and moves on, never failing the caller.
//!
//! Hard line: Scout never changes a price or creates a discount on its own.
//! The autonomous tasks only *fill blanks* — missing meta descriptions on
//! products and collections, missing image alt text. The finders (spike
//! watch, broken-link scan) only *report*.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::db::Db;
use crate::models::{Shop, StoreSettings};
use crate::shopify_client::ShopifyClient;

/// Don't run the same task for the same shop more than this often. The
/// dashboard polls every ~11 min; upkeep once every few hours is plenty and
/// keeps well clear of Shopify's rate limits.
const TASK_INTERVAL: Duration = Duration::from_secs(6 * 3600);
/// The link scan is heavier (one request per product) -- run it less often.
const LINK_SCAN_INTERVAL: Duration = Duration::from_secs(24 * 3600);

fn last_run() -> &'static Mutex<HashMap<(i64, &'static str), Instant>> {
    static M: OnceLock<Mutex<HashMap<(i64, &'static str), Instant>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True (and records the run) if `task` for `shop_id` hasn't run within
/// `every`. In-process only: a restart lets every task run once more, which
/// is harmless for idempotent upkeep.
fn due(shop_id: i64, task: &'static str, every: Duration) -> bool {
    let mut m = last_run().lock().unwrap();
    let now = Instant::now();
    match m.get(&(shop_id, task)) {
        Some(t) if now.duration_since(*t) < every => false,
        _ => {
            m.insert((shop_id, task), now);
            true
        }
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Kick off Scout's upkeep and finders on a background thread so the
/// insights response the dashboard is waiting on returns immediately -- the
/// link scan alone can be dozens of HTTP requests.
pub fn run_autonomy(db: &Db, config: &Config, shopify: &Arc<ShopifyClient>, shop: &Shop) {
    let db = db.clone();
    let config = config.clone();
    let shopify = Arc::clone(shopify);
    let shop = shop.clone();
    std::thread::spawn(move || run_autonomy_blocking(&db, &config, &shopify, &shop));
}

fn run_autonomy_blocking(db: &Db, config: &Config, shopify: &ShopifyClient, shop: &Shop) {
    let settings = match db.store_settings(shop.id) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, shop = %shop.shop_domain, "scout: could not load settings");
            return;
        }
    };

    tracing::info!(
        shop = %shop.shop_domain,
        coll_seo = settings.autonomous_seo_update,
        fill_seo = settings.autonomous_fill_seo,
        fill_alt = settings.autonomous_fill_alt,
        check_links = settings.scout_check_links,
        "scout: run_autonomy start"
    );

    // Spike/surge watching is always on -- it's free (reads the weekly
    // summary we already compute, no Shopify calls) and only ever reports.
    if due(shop.id, "spikes", TASK_INTERVAL) {
        guard("watch_spikes", &shop.shop_domain, || watch_spikes(db, shop));
    }

    let token = match crate::token::valid_for(db, config, shopify, shop.id) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, shop = %shop.shop_domain, "scout: no usable token");
            return;
        }
    };

    if settings.scout_check_links && due(shop.id, "links", LINK_SCAN_INTERVAL) {
        guard("check_links", &shop.shop_domain, || {
            check_links(db, shopify, shop.id, &shop.shop_domain, &token)
        });
    }

    run_acting_tasks(db, shopify, shop, &token, &settings);
}

fn run_acting_tasks(
    db: &Db,
    shopify: &ShopifyClient,
    shop: &Shop,
    token: &str,
    settings: &StoreSettings,
) {
    // `autonomous_seo_update` now drives collection meta descriptions.
    // (Whole-catalogue product "refresh" is a one-tap button on the
    // Real-Time Action page -- no need to duplicate it as an autopilot.)
    if settings.autonomous_seo_update && due(shop.id, "coll_seo", TASK_INTERVAL) {
        guard("coll_seo", &shop.shop_domain, || {
            let n = fill_missing_collection_seo(shopify, &shop.shop_domain, token);
            if n > 0 {
                let _ = db.append_audit(
                    shop.id,
                    "gaugedata",
                    "scout_coll_seo",
                    Some(&format!("wrote a search description for {n} collection{} that had none", if n == 1 { "" } else { "s" })),
                    None,
                    now_millis(),
                );
            }
        });
    }

    if settings.autonomous_fill_seo && due(shop.id, "fill_seo", TASK_INTERVAL) {
        guard("fill_seo", &shop.shop_domain, || {
            let n = fill_missing_seo(shopify, &shop.shop_domain, token);
            if n > 0 {
                let _ = db.append_audit(
                    shop.id,
                    "gaugedata",
                    "scout_fill_seo",
                    Some(&format!("wrote a search description for {n} product{} that had none", if n == 1 { "" } else { "s" })),
                    None,
                    now_millis(),
                );
            }
        });
    }

    if settings.autonomous_fill_alt && due(shop.id, "fill_alt", TASK_INTERVAL) {
        guard("fill_alt", &shop.shop_domain, || {
            let n = fill_missing_alt(shopify, &shop.shop_domain, token);
            if n > 0 {
                let _ = db.append_audit(
                    shop.id,
                    "gaugedata",
                    "scout_fill_alt",
                    Some(&format!("added alt text to {n} product image{} that had none", if n == 1 { "" } else { "s" })),
                    None,
                    now_millis(),
                );
            }
        });
    }
}

fn guard(task: &str, shop_domain: &str, f: impl FnOnce()) {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    if r.is_err() {
        tracing::warn!(%task, %shop_domain, "scout task panicked");
    }
}

// ---------------------------------------------------------------------------
// Finder: spike / surge alerts
// ---------------------------------------------------------------------------

fn watch_spikes(db: &Db, shop: &Shop) {
    let Ok(summary_json) = crate::telemetry::weekly_summary(shop, db) else {
        return;
    };
    let v: serde_json::Value = serde_json::from_str(&summary_json).unwrap_or_default();
    let starts = v["checkoutStarts"].as_u64().unwrap_or(0);
    let errors = v["checkoutErrors"].as_u64().unwrap_or(0);
    let now = now_millis();

    // A checkout-failure rate this high is worth a look regardless of volume.
    if errors >= 3 && (starts == 0 || (errors as f64) / (errors + starts) as f64 >= 0.25) {
        let _ = db.insert_alert(
            shop.id,
            "info",
            "high",
            "Checkout is failing more than it should",
            &format!(
                "{errors} checkout{} failed this week. Open a checkout yourself on desktop and mobile and watch for a step that errors -- a payment method, a shipping rate, or a required field.",
                if errors == 1 { "" } else { "s" }
            ),
            r#"{"type":"info"}"#,
            "spike:checkout_errors",
            now,
        );
    }

    // One page pulling the large majority of traffic -- a hit worth leaning into.
    if let Some(pages) = v["topPages"].as_array() {
        let total: u64 = pages.iter().filter_map(|p| p["count"].as_u64()).sum();
        if let Some(top) = pages.first() {
            let c = top["count"].as_u64().unwrap_or(0);
            if total >= 20 && c * 100 / total.max(1) >= 60 {
                let name = top["name"].as_str().unwrap_or("one page");
                let _ = db.insert_alert(
                    shop.id,
                    "info",
                    "medium",
                    "Most of your traffic is going to one page",
                    &format!(
                        "\"{name}\" is getting {c} of {total} visits this week. Whatever is sending people there is working -- consider putting your best offer or your clearest call-to-action on that page."
                    ),
                    r#"{"type":"info"}"#,
                    "spike:traffic_concentration",
                    now,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Finder: broken-link scan
// ---------------------------------------------------------------------------

const ACTIVE_PRODUCT_URLS_QUERY: &str = r#"
  query ScoutLinkScan($cursor: String) {
    products(first: 50, after: $cursor, query: "status:active") {
      pageInfo { hasNextPage endCursor }
      edges { node { title onlineStoreUrl } }
    }
  }
"#;

fn check_links(db: &Db, shopify: &ShopifyClient, shop_id: i64, shop_domain: &str, token: &str) {
    let http = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    let mut cursor: Option<String> = None;
    let mut checked = 0u32;
    let mut broken: Vec<String> = Vec::new();

    // Cap the scan so it never becomes a crawl of a huge catalogue.
    while checked < 300 {
        let page = match shopify.graphql(
            shop_domain,
            token,
            ACTIVE_PRODUCT_URLS_QUERY,
            serde_json::json!({ "cursor": cursor }),
        ) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, %shop_domain, "scout link scan: query failed");
                break;
            }
        };
        let edges = page["data"]["products"]["edges"].as_array().cloned().unwrap_or_default();
        if edges.is_empty() {
            break;
        }
        for e in &edges {
            let url = match e["node"]["onlineStoreUrl"].as_str() {
                Some(u) if !u.is_empty() => u,
                _ => continue, // not published to the online store
            };
            checked += 1;
            let ok = http
                .get(url)
                .send()
                .map(|r| r.status().is_success() || r.status().is_redirection())
                .unwrap_or(false);
            if !ok {
                let title = e["node"]["title"].as_str().unwrap_or(url);
                broken.push(title.to_string());
            }
        }
        let pi = &page["data"]["products"]["pageInfo"];
        if pi["hasNextPage"].as_bool().unwrap_or(false) {
            cursor = pi["endCursor"].as_str().map(str::to_string);
        } else {
            break;
        }
    }

    if broken.is_empty() {
        return;
    }
    let extra = broken.len().saturating_sub(5);
    let mut list = broken.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if extra > 0 {
        list.push_str(&format!(", and {extra} more"));
    }
    let _ = db.insert_alert(
        shop_id,
        "info",
        "high",
        "Some product pages aren't loading",
        &format!(
            "{} product page{} didn't load when Scout checked ({list}). Open each in your storefront -- a product set back to draft, or a changed handle, will do this.",
            broken.len(),
            if broken.len() == 1 { "" } else { "s" }
        ),
        r#"{"type":"info"}"#,
        "scan:broken_links",
        now_millis(),
    );
}

// ---------------------------------------------------------------------------
// Action: fill missing SEO meta descriptions
// ---------------------------------------------------------------------------

// Same reasoning as the alt-text caps: clear a normal catalogue in one run,
// stay well under Shopify's cost budget, let a big store finish next run.
const SEO_MAX_PRODUCTS: usize = 600;
const SEO_MAX_WRITES: u32 = 40;

const PRODUCTS_MISSING_SEO_QUERY: &str = r#"
  query ScoutMissingSeo($cursor: String) {
    products(first: 25, after: $cursor, query: "status:active") {
      edges { node { id title description(truncateAt: 260) seo { description } } }
      pageInfo { hasNextPage endCursor }
    }
  }
"#;

const PRODUCT_SEO_UPDATE_MUTATION: &str = r#"
  mutation ScoutSetSeoDescription($input: ProductInput!) {
    productUpdate(input: $input) {
      product { id }
      userErrors { field message }
    }
  }
"#;

fn fill_missing_seo(shopify: &ShopifyClient, shop_domain: &str, token: &str) -> u32 {
    let mut cursor: Option<String> = None;
    let mut scanned = 0usize;
    let mut filled = 0u32;

    'pages: loop {
        let page = match shopify.graphql(
            shop_domain,
            token,
            PRODUCTS_MISSING_SEO_QUERY,
            serde_json::json!({ "cursor": cursor }),
        ) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, %shop_domain, "scout fill_seo: query failed");
                break;
            }
        };
        let products = &page["data"]["products"];
        let edges = products["edges"].as_array().cloned().unwrap_or_default();
        if edges.is_empty() {
            break;
        }

        for e in &edges {
            scanned += 1;
            let node = &e["node"];
            let existing = node["seo"]["description"].as_str().unwrap_or("").trim();
            if existing.is_empty() {
                if let Some(id) = node["id"].as_str() {
                    let title = node["title"].as_str().unwrap_or("").trim();
                    let body = node["description"].as_str().unwrap_or("").trim();
                    let desc = build_seo_description(title, body);
                    if !desc.is_empty() {
                        let vars = serde_json::json!({
                            "input": { "id": id, "seo": { "description": desc } }
                        });
                        match shopify.graphql(shop_domain, token, PRODUCT_SEO_UPDATE_MUTATION, vars) {
                            Ok(resp) => {
                                let errs = resp["data"]["productUpdate"]["userErrors"]
                                    .as_array()
                                    .cloned()
                                    .unwrap_or_default();
                                if errs.is_empty() {
                                    filled += 1;
                                } else {
                                    tracing::warn!(%shop_domain, product = %id, ?errs, "scout fill_seo: productUpdate userErrors");
                                }
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, %shop_domain, product = %id, "scout fill_seo: mutation failed")
                            }
                        }
                        std::thread::sleep(Duration::from_millis(300));
                    }
                }
            }
            if filled >= SEO_MAX_WRITES || scanned >= SEO_MAX_PRODUCTS {
                break 'pages;
            }
        }

        if !products["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        cursor = products["pageInfo"]["endCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }

    tracing::info!(%shop_domain, scanned, filled, "scout fill_seo: done");
    filled
}

/// A ~150-character meta description from the product's own words. Prefers
/// the product body; falls back to the title. Never invents claims.
fn build_seo_description(title: &str, body: &str) -> String {
    let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let source = if body.chars().count() >= 30 { clean(body) } else { clean(title) };
    if source.is_empty() {
        return String::new();
    }
    let mut out: String = source.chars().take(155).collect();
    if source.chars().count() > 155 {
        // trim back to the last word boundary and add an ellipsis
        if let Some(sp) = out.rfind(' ') {
            out.truncate(sp);
        }
        out.push('…');
    }
    out
}

// ---------------------------------------------------------------------------
// Action: fill missing collection (category-page) meta descriptions
// ---------------------------------------------------------------------------

const COLLECTIONS_MISSING_SEO_QUERY: &str = r#"
  query ScoutMissingCollectionSeo($cursor: String) {
    collections(first: 25, after: $cursor) {
      edges { node { id title description(truncateAt: 260) seo { description } } }
      pageInfo { hasNextPage endCursor }
    }
  }
"#;

const COLLECTION_SEO_UPDATE_MUTATION: &str = r#"
  mutation ScoutSetCollectionSeo($input: CollectionInput!) {
    collectionUpdate(input: $input) {
      collection { id }
      userErrors { field message }
    }
  }
"#;

fn fill_missing_collection_seo(shopify: &ShopifyClient, shop_domain: &str, token: &str) -> u32 {
    let mut cursor: Option<String> = None;
    let mut scanned = 0usize;
    let mut filled = 0u32;

    'pages: loop {
        let page = match shopify.graphql(
            shop_domain,
            token,
            COLLECTIONS_MISSING_SEO_QUERY,
            serde_json::json!({ "cursor": cursor }),
        ) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, %shop_domain, "scout coll_seo: query failed");
                break;
            }
        };
        let collections = &page["data"]["collections"];
        let edges = collections["edges"].as_array().cloned().unwrap_or_default();
        if edges.is_empty() {
            break;
        }

        for e in &edges {
            scanned += 1;
            let node = &e["node"];
            if !node["seo"]["description"].as_str().unwrap_or("").trim().is_empty() {
                continue;
            }
            let Some(id) = node["id"].as_str() else { continue };
            let title = node["title"].as_str().unwrap_or("").trim();
            let body = node["description"].as_str().unwrap_or("").trim();
            let desc = build_seo_description(title, body);
            if desc.is_empty() {
                continue;
            }
            let vars = serde_json::json!({
                "input": { "id": id, "seo": { "description": desc } }
            });
            match shopify.graphql(shop_domain, token, COLLECTION_SEO_UPDATE_MUTATION, vars) {
                Ok(resp) => {
                    let errs = resp["data"]["collectionUpdate"]["userErrors"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    if errs.is_empty() {
                        filled += 1;
                    } else {
                        tracing::warn!(%shop_domain, collection = %id, ?errs, "scout coll_seo: userErrors");
                    }
                }
                Err(e) => tracing::warn!(error = %e, %shop_domain, collection = %id, "scout coll_seo: mutation failed"),
            }
            std::thread::sleep(Duration::from_millis(300));
            if filled >= SEO_MAX_WRITES || scanned >= SEO_MAX_PRODUCTS {
                break 'pages;
            }
        }

        if !collections["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        cursor = collections["pageInfo"]["endCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }

    tracing::info!(%shop_domain, scanned, filled, "scout coll_seo: done");
    filled
}

// ---------------------------------------------------------------------------
// Action: fill missing image alt text
// ---------------------------------------------------------------------------

// One pass caps: enough to clear a normal catalogue in a single run, small
// enough to stay well under Shopify's GraphQL cost budget. A bigger store
// finishes over the next run(s).
const ALT_MAX_PRODUCTS: usize = 600;
const ALT_MAX_IMAGES: usize = 120;

const PRODUCTS_MISSING_ALT_QUERY: &str = r#"
  query ScoutMissingAlt($cursor: String) {
    products(first: 25, after: $cursor, query: "status:active") {
      edges {
        node {
          id
          title
          media(first: 25) {
            edges { node { ... on MediaImage { id alt } } }
          }
        }
      }
      pageInfo { hasNextPage endCursor }
    }
  }
"#;

// productUpdateMedia only needs write_products (fileUpdate would need
// write_files, a much broader scope). It's flagged deprecated in favour of
// fileUpdate but still supported, and it's the only alt-text write that
// doesn't pull in file-library access.
const PRODUCT_UPDATE_MEDIA_MUTATION: &str = r#"
  mutation ScoutSetAlt($productId: ID!, $media: [UpdateMediaInput!]!) {
    productUpdateMedia(productId: $productId, media: $media) {
      media { ... on MediaImage { id } }
      mediaUserErrors { field message }
    }
  }
"#;

fn fill_missing_alt(shopify: &ShopifyClient, shop_domain: &str, token: &str) -> u32 {
    let mut cursor: Option<String> = None;
    let mut scanned = 0usize;
    let mut images_seen = 0u32;
    let mut planned = 0usize;
    // (productId, [{id, alt}]) for products that have at least one blank alt.
    let mut todo: Vec<(String, Vec<serde_json::Value>)> = Vec::new();

    'pages: loop {
        let page = match shopify.graphql(
            shop_domain,
            token,
            PRODUCTS_MISSING_ALT_QUERY,
            serde_json::json!({ "cursor": cursor }),
        ) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, %shop_domain, "scout fill_alt: query failed");
                break;
            }
        };
        let products = &page["data"]["products"];
        let edges = products["edges"].as_array().cloned().unwrap_or_default();
        if edges.is_empty() {
            break;
        }

        for e in &edges {
            scanned += 1;
            let pid = e["node"]["id"].as_str().unwrap_or("");
            let title = e["node"]["title"].as_str().unwrap_or("").trim();
            if pid.is_empty() || title.is_empty() {
                continue;
            }
            let media = e["node"]["media"]["edges"].as_array().cloned().unwrap_or_default();
            let mut items: Vec<serde_json::Value> = Vec::new();
            for (i, m) in media.iter().enumerate() {
                let node = &m["node"];
                let id = match node["id"].as_str() {
                    Some(x) => x,
                    None => continue,
                };
                images_seen += 1;
                let alt = node["alt"].as_str().unwrap_or("").trim();
                if !alt.is_empty() {
                    continue;
                }
                let text = if i == 0 {
                    title.to_string()
                } else {
                    format!("{title} — photo {}", i + 1)
                };
                items.push(serde_json::json!({ "id": id, "alt": text }));
                planned += 1;
            }
            if !items.is_empty() {
                todo.push((pid.to_string(), items));
            }
            if planned >= ALT_MAX_IMAGES || scanned >= ALT_MAX_PRODUCTS {
                break 'pages;
            }
        }

        if !products["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        cursor = products["pageInfo"]["endCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }

    tracing::info!(
        %shop_domain,
        scanned,
        images_seen,
        missing = planned,
        products_to_fix = todo.len(),
        "scout fill_alt: scan"
    );

    if todo.is_empty() {
        return 0;
    }

    let mut updated = 0u32;
    for (pid, media) in &todo {
        match shopify.graphql(
            shop_domain,
            token,
            PRODUCT_UPDATE_MEDIA_MUTATION,
            serde_json::json!({ "productId": pid, "media": media }),
        ) {
            Ok(resp) => {
                let result = &resp["data"]["productUpdateMedia"];
                let errs = result["mediaUserErrors"].as_array().cloned().unwrap_or_default();
                if !errs.is_empty() {
                    tracing::warn!(%shop_domain, product = %pid, ?errs, "scout fill_alt: mediaUserErrors");
                }
                if result.is_null() {
                    tracing::warn!(%shop_domain, product = %pid, resp = %resp, "scout fill_alt: productUpdateMedia returned no data");
                }
                updated += result["media"].as_array().map(|a| a.len() as u32).unwrap_or(0);
            }
            Err(e) => {
                tracing::warn!(error = %e, %shop_domain, product = %pid, "scout fill_alt: mutation failed");
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    tracing::info!(%shop_domain, updated, "scout fill_alt: done");
    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seo_description_prefers_body_and_trims_to_a_word() {
        let d = build_seo_description(
            "Blue Hat",
            "A warm merino wool beanie for cold mornings, hand finished, one size, ships in a recycled box within one business day from our workshop",
        );
        assert!(d.chars().count() <= 156);
        assert!(!d.contains("  "));
        assert!(d.starts_with("A warm merino wool beanie"));
    }

    #[test]
    fn seo_description_falls_back_to_title_when_body_is_thin() {
        assert_eq!(build_seo_description("Blue Hat", "  "), "Blue Hat");
        assert_eq!(build_seo_description("", ""), "");
    }

    #[test]
    fn due_throttles_repeat_runs() {
        assert!(due(99_001, "t", Duration::from_secs(3600)));
        assert!(!due(99_001, "t", Duration::from_secs(3600)));
        assert!(due(99_002, "t", Duration::from_secs(3600)));
    }
}
