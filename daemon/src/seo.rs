use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;

/// The "SEO bucket": a public, always-fresh JSON-LD @graph describing the
/// whole store -- Organization, WebSite (+SearchAction), and every active
/// product with offers. Hosted by GaugeData and kept current by the
/// products/update webhook (which pokes the cache), so crawlers, Search
/// Console, and any JSON-LD consumer can fetch one URL and get the complete,
/// correctly-structured picture of the store.
///
/// Public by design (only catalog data the storefront already shows); keyed
/// by shop domain. Cache TTL is the safety net so a burst of fetches never
/// hammers the Admin API.
const SEO_CACHE_TTL: Duration = Duration::from_secs(3600);

fn seo_cache() -> &'static Mutex<HashMap<String, (Instant, Vec<u8>)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Vec<u8>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drop the cached graph for a shop -- called from the products/update
/// webhook path so catalog changes are reflected on the next fetch.
pub fn invalidate(shop_domain: &str) {
    if let Ok(mut cache) = seo_cache().lock() {
        cache.remove(shop_domain);
    }
}

const STORE_PRODUCTS_QUERY: &str = r#"
    query SeoStoreProducts {
      shop { name description }
      products(first: 100, query: "status:active") {
        edges {
          node {
            title
            description(truncateAt: 500)
            handle
            updatedAt
            onlineStoreUrl
            featuredImage { url }
            priceRangeV2 { minVariantPrice { amount currencyCode } }
          }
        }
      }
    }
"#;

/// `GET /seo/store.js?shop=<domain>` -- the public JSON-LD @graph.
pub fn handle_seo_graph(
    request: &Request,
    db: &Db,
    config: &crate::config::Config,
    shopify: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let shop_domain = request
        .url()
        .split_once('?')
        .and_then(|(_, q)| q.split('&').find_map(|p| p.strip_prefix("shop=")))
        .ok_or_else(|| AppError::BadRequest("missing shop parameter".into()))?
        .to_string();

    if !shop_domain.ends_with(".myshopify.com") || shop_domain.contains('/') {
        return Err(AppError::BadRequest("invalid shop domain".into()));
    }

    let shop = db
        .find_shop_by_domain(&shop_domain)?
        .filter(|s| s.is_active)
        .ok_or(AppError::NotFound)?;

    if let Ok(cache) = seo_cache().lock() {
        if let Some((at, body)) = cache.get(&shop_domain) {
            if at.elapsed() < SEO_CACHE_TTL {
                return Ok(body.clone());
            }
        }
    }

    let access_token = crate::token::valid_for(db, config, shopify, shop.id)?;
    let response = shopify
        .graphql(
            &shop.shop_domain,
            &access_token,
            STORE_PRODUCTS_QUERY,
            serde_json::json!({}),
        )
        .map_err(|e| AppError::Internal(format!("store query failed: {e}")))?;

    if response.get("errors").is_some() {
        return Err(AppError::Internal("shopify graphql error".into()));
    }

    let store_url = format!("https://{shop_domain}");
    let shop_name = response["data"]["shop"]["name"]
        .as_str()
        .unwrap_or(&shop_domain);
    let shop_desc = response["data"]["shop"]["description"]
        .as_str()
        .unwrap_or("");

    let mut graph = vec![
        serde_json::json!({
            "@type": "Organization",
            "@id": format!("{store_url}#organization"),
            "name": shop_name,
            "url": store_url,
            "description": shop_desc,
        }),
        serde_json::json!({
            "@type": "WebSite",
            "@id": format!("{store_url}#website"),
            "url": store_url,
            "name": shop_name,
            "publisher": { "@id": format!("{store_url}#organization") },
            "potentialAction": {
                "@type": "SearchAction",
                "target": format!("{store_url}/search?q={{search_term_string}}"),
                "query-input": "required name=search_term_string"
            }
        }),
    ];

    if let Some(edges) = response["data"]["products"]["edges"].as_array() {
        for edge in edges {
            let node = &edge["node"];
            let handle = node["handle"].as_str().unwrap_or_default();
            if handle.is_empty() {
                continue;
            }
            let product_url = node["onlineStoreUrl"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{store_url}/products/{handle}"));
            let price = &node["priceRangeV2"]["minVariantPrice"];
            graph.push(serde_json::json!({
                "@type": "Product",
                "@id": format!("{product_url}#product"),
                "name": node["title"],
                "description": node["description"],
                "url": product_url,
                "image": node["featuredImage"]["url"],
                "dateModified": node["updatedAt"],
                "offers": {
                    "@type": "Offer",
                    "url": product_url,
                    "price": price["amount"],
                    "priceCurrency": price["currencyCode"],
                    "availability": "https://schema.org/InStock"
                }
            }));
        }
    }

    let body = serde_json::to_vec_pretty(&serde_json::json!({
        "@context": "https://schema.org",
        "@graph": graph
    }))
    .map_err(|e| AppError::Internal(format!("serialize failed: {e}")))?;

    if let Ok(mut cache) = seo_cache().lock() {
        cache.insert(shop_domain.clone(), (Instant::now(), body.clone()));
    }
    Ok(body)
}
