//! The missing description: what a shop should be telling search engines,
//! generated from what it already has.
//!
//! Two halves, and the split is the whole design:
//!
//! - **Hosted.** A real, static, fetchable file at a URL. Server-rendered, so
//!   it needs nothing from a crawler beyond an HTTP request, and it can be
//!   handed to Search Console directly.
//! - **Injected.** The pasted line puts what's missing onto each page as it
//!   renders — and checks it against that page first (see `tracker.rs`).
//!
//! Neither touches the shop's own files. Delete the line and the injection
//! stops; the hosted file is ours and disappears with the account.

use crate::errors::AppError;
use crate::scan::Product;
use crate::telemetry::json_escape;

/// A page's worth of description, keyed by the path it belongs on, so the
/// tracker can match `location.pathname` without asking us anything.
fn product_node(site: &str, p: &Product) -> Option<String> {
    let path = p.url.split_once("://")?.1.split_once('/').map(|(_, r)| format!("/{r}"))?;
    let price = p.price.clone()?;

    Some(format!(
        "{{\"path\":\"{}\",\"node\":{{\
           \"@type\":\"Product\",\
           \"@id\":\"{}#product\",\
           \"name\":\"{}\",\
           \"url\":\"{}\",\
           {}\
           \"offers\":{{\
             \"@type\":\"Offer\",\
             \"url\":\"{}\",\
             \"price\":\"{}\",\
             \"priceCurrency\":\"{}\",\
             \"availability\":\"https://schema.org/{}\"\
           }}\
         }},\"price\":\"{}\"}}",
        json_escape(&path),
        json_escape(&p.url),
        json_escape(&p.name),
        json_escape(&p.url),
        if p.has_image { "" } else { "" },
        json_escape(&p.url),
        json_escape(&price),
        json_escape(&p.currency),
        if p.in_stock { "InStock" } else { "OutOfStock" },
        json_escape(&price),
    ))
}

/// The whole description for a shop: who it is, what the site is, and every
/// product we could read a price for.
///
/// Products without a readable price are left out entirely. A `Product` with
/// no `Offer` is close to useless to a search engine, and inventing a price
/// to fill the gap is the one thing this must never do.
pub fn build(site_domain: &str, business: &str, products: &[Product]) -> String {
    let root = format!("https://{site_domain}");

    let pages: Vec<String> = products.iter().filter_map(|p| product_node(&root, p)).collect();

    format!(
        "{{\
          \"site\":\"{}\",\
          \"org\":{{\
            \"@context\":\"https://schema.org\",\
            \"@type\":\"Organization\",\
            \"@id\":\"{}/#organization\",\
            \"name\":\"{}\",\
            \"url\":\"{}\"\
          }},\
          \"website\":{{\
            \"@context\":\"https://schema.org\",\
            \"@type\":\"WebSite\",\
            \"@id\":\"{}/#website\",\
            \"url\":\"{}\",\
            \"name\":\"{}\",\
            \"publisher\":{{\"@id\":\"{}/#organization\"}},\
            \"potentialAction\":{{\
              \"@type\":\"SearchAction\",\
              \"target\":{{\"@type\":\"EntryPoint\",\"urlTemplate\":\"{}/?s={{search_term_string}}\"}},\
              \"query-input\":\"required name=search_term_string\"\
            }}\
          }},\
          \"pages\":[{}]\
        }}",
        json_escape(site_domain),
        json_escape(&root), json_escape(business), json_escape(&root),
        json_escape(&root), json_escape(&root), json_escape(business), json_escape(&root),
        json_escape(&root),
        pages.join(",")
    )
}

/// How long a description is good for before the refresher rebuilds it.
/// Catalogues change slowly; a shopper's pageview must never trigger a read of
/// the shop's own catalogue, so this is a floor rather than a target.
pub const FRESH_FOR_MS: i64 = 6 * 60 * 60 * 1000;

/// Build a site's description from scratch and keep it. Called by the
/// refresher, and once on demand when a site has never had one.
pub fn rebuild(db: &crate::db::Db, site_id: i64, domain: &str) -> Result<String, AppError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent("GaugeData/1.0 (+https://gaugedata.app)")
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let url = format!("https://{domain}");
    let home = client.get(&url).send().and_then(|r| r.text()).unwrap_or_default();
    let platform = crate::scan::detect_platform(&home);
    let products = crate::scan::read_catalogue(&client, &url, platform);
    let business = title_of(&home).unwrap_or_else(|| domain.to_string());

    let body = build(domain, &business, &products);
    let _ = db.put_site_graph(
        site_id,
        &body,
        products.len() as i64,
        crate::telemetry::now_millis(),
    );
    Ok(body)
}

/// `GET /g?key=` — the description the pasted line fetches, and the file a
/// shop owner can hand straight to Search Console.
///
/// Served from what we hold. A shopper waiting on a page must never wait on
/// us reading someone's catalogue.
/// The same description, in the one file AI assistants actually look for:
/// llms.txt. Markdown on purpose -- it is meant to be lifted into an
/// answer, not parsed into a knowledge panel. Nothing is invented here
/// either: what the graph doesn't know, the file doesn't say.
/// Product names arrive from store APIs wearing their HTML armor
/// (`Shirt &#8211; Green`). A person reading an answer deserves the
/// character, not the escape.
fn unescape_entities(s: &str) -> String {
    let mut out = s.to_string();
    for (ent, ch) in [
        ("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""),
        ("&#8211;", "\u{2013}"), ("&#8212;", "\u{2014}"), ("&#8216;", "\u{2018}"),
        ("&#8217;", "\u{2019}"), ("&#8220;", "\u{201C}"), ("&#8221;", "\u{201D}"),
        ("&#038;", "&"), ("&#38;", "&"), ("&nbsp;", " "),
    ] {
        out = out.replace(ent, ch);
    }
    // Numeric entities generally: &#NNNN;
    while let Some(start) = out.find("&#") {
        let Some(len) = out[start + 2..].find(';') else { break };
        let digits = &out[start + 2..start + 2 + len];
        let Ok(code) = digits.parse::<u32>() else { break };
        let Some(ch) = char::from_u32(code) else { break };
        out.replace_range(start..start + 2 + len + 1, &ch.to_string());
    }
    out
}

pub fn llms_from_graph(graph_body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(graph_body).unwrap_or_default();
    let site = v["site"].as_str().unwrap_or_default();
    let name = v["org"]["name"].as_str().unwrap_or(site);
    let root = format!("https://{site}");

    let name = unescape_entities(name);
    let mut out = String::new();
    out.push_str(&format!("# {name}\n\n"));
    out.push_str(&format!(
        "> {name} is an online store at {root}. Below is every product, its price, and where to buy it.\n\n"
    ));

    out.push_str("## Products\n\n");
    let pages = v["pages"].as_array().cloned().unwrap_or_default();
    if pages.is_empty() {
        out.push_str("The catalogue is being read. Check back shortly.\n");
    }
    for p in &pages {
        let node = &p["node"];
        let name = unescape_entities(node["name"].as_str().unwrap_or("Product"));
        let url = node["url"].as_str().unwrap_or(root.as_str());
        let offers = &node["offers"];
        let price = offers["price"].as_str().unwrap_or("");
        let currency = offers["priceCurrency"].as_str().unwrap_or("");
        let stock = if offers["availability"].as_str() == Some("https://schema.org/OutOfStock") {
            " — currently out of stock"
        } else {
            ""
        };
        let priced = if price.is_empty() {
            String::new()
        } else {
            format!(" — {price} {currency}")
        };
        out.push_str(&format!("- [{name}]({url}){priced}{stock}\n"));
    }

    out.push_str("\n## Visit\n\n");
    out.push_str(&format!("- Store: {root}\n"));
    out.push_str(&format!("- Structured data: {}\n", format!("{root}/g")));
    out
}

/// The same catalogue, as a machine feed for agents and comparison
/// shoppers' tools: one JSON document, name and price and where to buy.
pub fn catalog_from_graph(graph_body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(graph_body).unwrap_or_default();
    let site = v["site"].as_str().unwrap_or_default();
    let name = v["org"]["name"].as_str().unwrap_or(site);
    let pages = v["pages"].as_array().cloned().unwrap_or_default();
    let items: Vec<String> = pages
        .iter()
        .filter_map(|p| {
            let node = &p["node"];
            let offers = &node["offers"];
            Some(format!(
                "{{\"name\":\"{}\",\"url\":\"{}\",\"price\":\"{}\",\"priceCurrency\":\"{}\",\"availability\":\"{}\"}}",
                crate::telemetry::json_escape(&unescape_entities(node["name"].as_str().unwrap_or(""))),
                crate::telemetry::json_escape(node["url"].as_str().unwrap_or("")),
                crate::telemetry::json_escape(offers["price"].as_str().unwrap_or("")),
                crate::telemetry::json_escape(offers["priceCurrency"].as_str().unwrap_or("")),
                crate::telemetry::json_escape(
                    offers["availability"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("")
                ),
            ))
        })
        .collect();
    format!(
        "{{\"store\":\"{}\",\"name\":\"{}\",\"count\":{},\"products\":[{}]}}",
        crate::telemetry::json_escape(site),
        crate::telemetry::json_escape(name),
        items.len(),
        items.join(",")
    )
}

pub fn handle_catalog(query: &str, db: &crate::db::Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    let body = match db.site_graph(site_id) {
        Ok(Some((body, _, _))) => body,
        _ => {
            let Some((_, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
            else {
                return Err(AppError::NotFound);
            };
            rebuild(db, site_id, &domain)?
        }
    };
    Ok(catalog_from_graph(&body).into_bytes())
}

pub fn handle_llms(query: &str, db: &crate::db::Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((site_id, _domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let body = match db.site_graph(site_id) {
        Ok(Some((body, _, _))) => body,
        _ => {
            let Some((_, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
            else {
                return Err(AppError::NotFound);
            };
            rebuild(db, site_id, &domain)?
        }
    };
    Ok(llms_from_graph(&body).into_bytes())
}

pub fn handle_graph(query: &str, db: &crate::db::Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((_, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let site_id = db
        .site_by_key(key)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .map(|(id, _)| id)
        .ok_or(AppError::NotFound)?;

    if let Ok(Some((body, _, _))) = db.site_graph(site_id) {
        return Ok(body.into_bytes());
    }

    // First ever request for this site: build it once, now, so a shop that
    // has only just pasted the line sees it working immediately.
    rebuild(db, site_id, &domain).map(String::into_bytes)
}

/// A shop's name from its own `<title>`, minus the tagline most themes append.
pub fn title_of(html: &str) -> Option<String> {
    let start = html.find("<title")?;
    let open = html[start..].find('>')? + start + 1;
    let close = html[open..].find("</title>")? + open;
    let raw = html[open..close].trim();
    let name = raw
        .split(|c| c == '|' || c == '–' || c == '—')
        .next()?
        .trim();
    (!name.is_empty() && name.len() < 120).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, url: &str, price: Option<&str>, stock: bool) -> Product {
        Product {
            name: name.into(),
            url: url.into(),
            price: price.map(str::to_string),
            currency: "USD".into(),
            has_image: true,
            has_description: true,
            rating: 0.0,
            in_stock: stock,
        }
    }

    #[test]
    fn a_product_without_a_price_is_left_out_not_invented() {
        let g = build(
            "shop.test",
            "Shop",
            &[
                p("Has one", "https://shop.test/product/a", Some("18.95"), true),
                p("Has none", "https://shop.test/product/b", None, true),
            ],
        );
        assert!(g.contains("Has one"));
        assert!(!g.contains("Has none"), "never publish a product we can't price");
    }

    #[test]
    fn stock_is_reported_as_it_is() {
        let out = build("shop.test", "Shop", &[p("X", "https://shop.test/p/x", Some("1.00"), false)]);
        assert!(out.contains("OutOfStock"));
        let inn = build("shop.test", "Shop", &[p("X", "https://shop.test/p/x", Some("1.00"), true)]);
        assert!(inn.contains("InStock"));
    }

    #[test]
    fn the_graph_is_valid_json_with_an_awkward_shop_name() {
        let g = build(
            "shop.test",
            "Bob's \"Best\" Buttons & Co",
            &[p("A \"good\" one", "https://shop.test/p/a", Some("2.00"), true)],
        );
        serde_json::from_str::<serde_json::Value>(&g).expect("must be valid JSON");
    }

    #[test]
    fn paths_are_matched_the_way_a_browser_sees_them() {
        let g = build("shop.test", "Shop", &[p("A", "https://shop.test/product/a", Some("1"), true)]);
        let v: serde_json::Value = serde_json::from_str(&g).unwrap();
        assert_eq!(v["pages"][0]["path"], "/product/a");
    }

    #[test]
    fn a_shops_own_name_is_used_not_its_tagline() {
        assert_eq!(title_of("<title>Barefoot Buttons | Guitar pedal parts</title>").unwrap(), "Barefoot Buttons");
        assert_eq!(title_of("<title>Shop — the best</title>").unwrap(), "Shop");
        assert_eq!(title_of("<title>  Plain  </title>").unwrap(), "Plain");
        assert!(title_of("<p>no title here</p>").is_none());
    }
}
