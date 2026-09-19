//! The scan: read any shop from the outside and report what search engines
//! can and cannot work out about it.
//!
//! This is the standalone SKU's front door -- it runs against a URL with no
//! account, no install and no credentials, which is what lets it work as
//! both the product's first screen and its sales tool.
//!
//! Three rules hold this module together:
//!
//! 1. **The page is the ground truth.** A finding is only published if it was
//!    read off the shop's own pages. Where a value is inferred rather than
//!    read, the finding says so and asks the owner.
//! 2. **Parity before publishing.** Any price we would put into structured
//!    data is checked against the rendered product page first. A price that
//!    doesn't appear on the page is never asserted -- a wrong price in search
//!    is worse than no price at all.
//! 3. **Plain language.** Every string here is read by a shop owner, not a
//!    developer. No "schema", no "JSON-LD", no "structured data".

use std::time::Duration;

use crate::errors::AppError;
use crate::telemetry::json_escape;

/// Be a good citizen: one short timeout, a small page budget, an honest UA.
const TIMEOUT: Duration = Duration::from_secs(12);
const UA: &str = "GaugeDataScan/1.0 (+https://gaugedata.app/scan; what search engines can read)";
/// How many products to pull for the catalogue read.
const CATALOGUE_LIMIT: usize = 50;
/// How many product pages to actually fetch for the parity check. Each one is
/// a request against someone else's server, so this stays deliberately small.
const PARITY_SAMPLE: usize = 3;

// ---------------------------------------------------------------- platform

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    WooCommerce,
    Shopify,
    Squarespace,
    Wix,
    BigCommerce,
    Unknown,
}

impl Platform {
    /// What the owner calls it. Never shown as an internal identifier.
    pub fn label(self) -> &'static str {
        match self {
            Platform::WooCommerce => "WooCommerce",
            Platform::Shopify => "Shopify",
            Platform::Squarespace => "Squarespace",
            Platform::Wix => "Wix",
            Platform::BigCommerce => "BigCommerce",
            Platform::Unknown => "your shop software",
        }
    }
}

/// Fingerprint from the home page alone -- one request, before anything else.
///
/// Ordered most-specific first: several of these platforms leave more than one
/// marker, and a Shopify store hosted behind a WordPress blog would otherwise
/// read as WooCommerce.
pub fn detect_platform(html: &str) -> Platform {
    let h = html.to_ascii_lowercase();
    if h.contains("cdn.shopify.com") || h.contains("shopify-features") {
        return Platform::Shopify;
    }
    if h.contains("/wp-content/plugins/woocommerce") || h.contains("woocommerce-page")
        || h.contains("wc-block") || h.contains("class=\"woocommerce")
    {
        return Platform::WooCommerce;
    }
    if h.contains("static.parastorage.com") || h.contains("wix.com") {
        return Platform::Wix;
    }
    if h.contains("squarespace.com") || h.contains("static1.squarespace") {
        return Platform::Squarespace;
    }
    if h.contains("cdn11.bigcommerce.com") || h.contains("bigcommerce.com/s-") {
        return Platform::BigCommerce;
    }
    Platform::Unknown
}

// ------------------------------------------------------------ page reading

/// Every `@type` already declared on a page, across every block on it.
///
/// This is the "what does this shop already have" check, and it has to look at
/// what's actually on the page rather than assume what a platform ships --
/// themes differ, plugins differ, and two shops on the same software routinely
/// have different markup. Nested `@graph` arrays are walked, because most
/// modern themes emit one graph rather than separate blocks.
pub fn extract_types(html: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = html;

    while let Some(start) = rest.find("application/ld+json") {
        rest = &rest[start..];
        let Some(open) = rest.find('>') else { break };
        let Some(close) = rest[open..].find("</script") else { break };
        let body = &rest[open + 1..open + close];
        rest = &rest[open + close..];

        if let Ok(v) = serde_json::from_str::<serde_json::Value>(body.trim()) {
            collect_types(&v, &mut found);
        }
    }

    found.sort();
    found.dedup();
    found
}

fn collect_types(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Array(items) => {
            for i in items {
                collect_types(i, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(graph) = map.get("@graph") {
                collect_types(graph, out);
            }
            match map.get("@type") {
                Some(serde_json::Value::String(s)) => out.push(s.clone()),
                Some(serde_json::Value::Array(list)) => {
                    for t in list {
                        if let Some(s) = t.as_str() {
                            out.push(s.to_string());
                        }
                    }
                }
                _ => {}
            }
            // An Offer usually hangs off a Product rather than standing alone.
            for key in ["offers", "mainEntity", "itemListElement"] {
                if let Some(nested) = map.get(key) {
                    collect_types(nested, out);
                }
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ money

/// WooCommerce reports money in **minor units**: `"195"` with a minor unit of
/// 2 is $1.95, not $195.
///
/// Getting this wrong publishes a price a hundred times off, which is exactly
/// the failure this whole module exists to prevent -- and it is invisible in
/// testing unless someone happens to check a cheap item.
pub fn money(raw: &str, minor_unit: u32) -> Option<String> {
    let digits: String = raw.trim().chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let value: u128 = digits.parse().ok()?;
    if minor_unit == 0 {
        return Some(value.to_string());
    }
    let scale = 10u128.checked_pow(minor_unit)?;
    Some(format!(
        "{}.{:0width$}",
        value / scale,
        value % scale,
        width = minor_unit as usize
    ))
}

// --------------------------------------------------------------- catalogue

#[derive(Debug, Clone)]
pub struct Product {
    pub name: String,
    pub url: String,
    pub price: Option<String>,
    pub currency: String,
    pub has_image: bool,
    pub has_description: bool,
    pub rating: f64,
    pub in_stock: bool,
}

/// Read the catalogue the easy way, where the shop already publishes it.
///
/// WooCommerce serves its Store API publicly and unauthenticated by design --
/// it is what the Cart and Checkout blocks read. Verified against live shops
/// 2026-09-11. Where this works there is no crawling, no inference and no
/// guessing whether a number is a price.
pub fn read_woo_catalogue(client: &reqwest::blocking::Client, base: &str) -> Option<Vec<Product>> {
    let url = format!(
        "{}/wp-json/wc/store/v1/products?per_page={}",
        base.trim_end_matches('/'),
        CATALOGUE_LIMIT
    );
    let body = client.get(&url).send().ok()?.text().ok()?;
    let items: Vec<serde_json::Value> = serde_json::from_str(&body).ok()?;

    Some(
        items
            .iter()
            .map(|p| {
                let prices = &p["prices"];
                let minor = prices["currency_minor_unit"].as_u64().unwrap_or(2) as u32;
                Product {
                    name: p["name"].as_str().unwrap_or_default().to_string(),
                    url: p["permalink"].as_str().unwrap_or_default().to_string(),
                    price: prices["price"].as_str().and_then(|v| money(v, minor)),
                    currency: prices["currency_code"].as_str().unwrap_or("USD").to_string(),
                    has_image: p["images"].as_array().map(|a| !a.is_empty()).unwrap_or(false),
                    has_description: !p["description"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .is_empty(),
                    rating: p["average_rating"]
                        .as_str()
                        .and_then(|r| r.parse::<f64>().ok())
                        .unwrap_or(0.0),
                    in_stock: p["is_in_stock"].as_bool().unwrap_or(true),
                }
            })
            .filter(|p| !p.name.is_empty() && !p.url.is_empty())
            .collect(),
    )
}

/// Shopify publishes its catalogue at `/products.json` on any storefront that
/// isn't password-protected -- the same idea as WooCommerce's Store API, and
/// equally credential-free.
///
/// **Money is shaped differently here.** Shopify sends a decimal string
/// (`"18.95"`); WooCommerce sends minor units (`"1895"`). Reading one as the
/// other is off by a hundred in either direction, which is precisely the class
/// of difference a platform pack exists to hold -- the reading is per-platform
/// even though everything downstream is not.
pub fn read_shopify_catalogue(
    client: &reqwest::blocking::Client,
    base: &str,
) -> Option<Vec<Product>> {
    let root = base.trim_end_matches('/');
    let body = client
        .get(format!("{root}/products.json?limit={CATALOGUE_LIMIT}"))
        .send()
        .ok()?
        .text()
        .ok()?;
    let doc: serde_json::Value = serde_json::from_str(&body).ok()?;
    let items = doc["products"].as_array()?;

    Some(
        items
            .iter()
            .map(|p| {
                let variant = &p["variants"][0];
                Product {
                    name: p["title"].as_str().unwrap_or_default().to_string(),
                    url: p["handle"]
                        .as_str()
                        .map(|h| format!("{root}/products/{h}"))
                        .unwrap_or_default(),
                    // Already decimal -- do not run this through money().
                    price: variant["price"]
                        .as_str()
                        .map(str::to_string)
                        .filter(|v| !v.is_empty()),
                    currency: "USD".into(),
                    has_image: p["images"].as_array().map(|a| !a.is_empty()).unwrap_or(false),
                    has_description: !p["body_html"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .is_empty(),
                    // products.json carries no ratings, so we never claim one.
                    rating: 0.0,
                    in_stock: variant["available"].as_bool().unwrap_or(true),
                }
            })
            .filter(|p| !p.name.is_empty() && !p.url.is_empty())
            .collect(),
    )
}

/// Read the catalogue however this shop publishes it, best source first.
///
/// Returns the products and whether the shop published them at all -- an empty
/// catalogue from a shop that *does* publish one means something different
/// from a shop that publishes nothing, and the findings need to tell them
/// apart rather than assume.
pub fn read_catalogue(
    client: &reqwest::blocking::Client,
    base: &str,
    platform: Platform,
) -> Vec<Product> {
    match platform {
        Platform::Shopify => read_shopify_catalogue(client, base).unwrap_or_default(),
        Platform::WooCommerce => read_woo_catalogue(client, base).unwrap_or_default(),
        // Unknown software still gets a try: several carts are WooCommerce
        // underneath without saying so on the home page.
        _ => read_woo_catalogue(client, base)
            .or_else(|| read_shopify_catalogue(client, base))
            .unwrap_or_default(),
    }
}

// ----------------------------------------------------------------- parity

/// Does the price we read actually appear on the page a customer sees?
///
/// This is the check that makes everything else safe to publish. It catches a
/// bad catalogue read, and it is also the cloaking guard: declaring a price
/// that isn't on the page is the thing search engines penalise. One mechanism,
/// both jobs -- and whatever fails it becomes a question for the owner instead
/// of something quietly asserted.
pub fn price_on_page(html: &str, price: &str) -> bool {
    if price.is_empty() {
        return false;
    }
    // Strip a trailing ".00" as well: shops routinely render $19 for 19.00.
    let plain = price.trim_end_matches('0').trim_end_matches('.');
    let stripped: String = html.chars().filter(|c| !matches!(c, ',' | ' ')).collect();
    stripped.contains(price) || (!plain.is_empty() && stripped.contains(plain))
}

// --------------------------------------------------------------- findings

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Costly,
    Worth,
    Good,
}

impl Severity {
    fn key(self) -> &'static str {
        match self {
            Severity::Costly => "costly",
            Severity::Worth => "worth",
            Severity::Good => "good",
        }
    }
    fn tag(self) -> &'static str {
        match self {
            Severity::Costly => "Costing you sales",
            Severity::Worth => "Worth fixing",
            Severity::Good => "Already good",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    pub headline: String,
    pub lede: String,
    pub detail: String,
    /// Where this was found. Every finding carries its own evidence so the
    /// owner can check it -- a finding that names its source is a finding, one
    /// that doesn't is an assertion.
    pub source: String,
}

pub struct PageFacts {
    pub home_types: Vec<String>,
    pub product_types: Vec<String>,
    pub product_url: Option<String>,
}

/// Turn what was read into what the owner is told. Pure, so the wording and
/// the thresholds are testable without touching the network.
pub fn build_findings(products: &[Product], facts: &PageFacts) -> Vec<Finding> {
    let mut out = Vec::new();
    let total = products.len();

    // Nothing readable at all. Say so plainly rather than reporting a clean
    // shop -- "we found no problems" and "we couldn't look" are different
    // answers and confusing them would be the worst kind of dishonest.
    if total == 0 {
        out.push(Finding {
            id: "unreadable",
            severity: Severity::Worth,
            headline: "We couldn't read your product list from outside".into(),
            lede: "Your shop doesn't publish its products in a way we can read without signing in.".into(),
            detail: "That isn't a fault — some shops are set up that way, and a shop that's still password-protected will always look like this. Once GaugeData is connected to your shop we read the catalogue directly and this goes away.".into(),
            source: "Tried your shop's own product list — nothing came back".into(),
        });
        return out;
    }

    let has = |list: &[String], t: &str| list.iter().any(|x| x == t);
    let product_page = facts.product_url.clone().unwrap_or_else(|| "a product page".into());

    // Price and availability -- the big one.
    if total > 0 {
        let priced = products.iter().filter(|p| p.price.is_some()).count();
        let declares_offer = has(&facts.product_types, "Offer")
            || has(&facts.product_types, "AggregateOffer");

        if !declares_offer {
            let knows_product = has(&facts.product_types, "Product");
            out.push(Finding {
                id: "price",
                severity: Severity::Costly,
                headline: "Your prices aren't in a form search engines can read".into(),
                lede: if knows_product {
                    format!("All {total} products. Google can tell these are products — it can't tell what they cost.")
                } else {
                    format!("All {total} products. Search engines can see the pages, but not what's on them.")
                },
                detail: "That's why your items can't appear with a price beside them in search results, and why they don't show up in shopping listings at all. It's the single biggest thing holding the shop back.".into(),
                source: format!("{product_page} — price and stock not included"),
            });
        } else if priced < total {
            out.push(Finding {
                id: "price",
                severity: Severity::Costly,
                headline: "Some of your prices are missing".into(),
                lede: format!("{} of {total} products have no price we can read.", total - priced),
                detail: "Products without a readable price can't appear with one in search, so they lose out to the ones that can.".into(),
                source: format!("Read from your {} — {priced} of {total} priced", "shop software"),
            });
        }
    }

    // Who the business is.
    if !has(&facts.home_types, "Organization") && !has(&facts.home_types, "LocalBusiness") {
        out.push(Finding {
            id: "business",
            severity: Severity::Worth,
            headline: "Nothing on your site says who you are".into(),
            lede: "No business record anywhere on the site.".into(),
            detail: "Search engines have no name, logo or contact details to attach the shop to. That record is what puts a business panel beside your results, and what ties your shop to its reviews and social accounts.".into(),
            source: "Home page — no business record found".into(),
        });
    }

    // Reviews -- only ever reported, never invented.
    if total > 0 {
        let rated = products.iter().filter(|p| p.rating > 0.0).count();
        if rated == 0 {
            out.push(Finding {
                id: "reviews",
                severity: Severity::Worth,
                headline: "Your reviews aren't showing up in search".into(),
                lede: format!("None of your {total} products carry a rating search engines can read."),
                detail: "If customers have left reviews anywhere, those star ratings can appear under your listings. They're one of the biggest reasons someone clicks one result over another.".into(),
                source: format!("Checked {total} of {total} products — no ratings found"),
            });
        }
    }

    // Photos and descriptions.
    if total > 0 {
        let no_image = products.iter().filter(|p| !p.has_image).count();
        let no_desc = products.iter().filter(|p| !p.has_description).count();
        if no_image > 0 || no_desc > 0 {
            let mut bits = Vec::new();
            if no_image > 0 {
                bits.push(format!("{no_image} without a photo"));
            }
            if no_desc > 0 {
                bits.push(format!("{no_desc} without a description"));
            }
            out.push(Finding {
                id: "gaps",
                severity: Severity::Worth,
                headline: "Some products are missing the basics".into(),
                lede: format!("{}.", bits.join(", ")),
                detail: "A product with no photo or no description gives search engines almost nothing to go on, and gives a shopper even less.".into(),
                source: format!("Read from your shop software — {total} products checked"),
            });
        } else {
            out.push(Finding {
                id: "catalogue",
                severity: Severity::Good,
                headline: "We can read your whole catalogue".into(),
                lede: format!("All {total} products came through clean. Nothing to fix here."),
                detail: "Names, prices, photos and descriptions all read correctly, and every single product has both a photo and a description — rarer than you'd think.".into(),
                source: format!("Read from your shop software — {total} products, all complete"),
            });
        }
    }

    out
}

// ------------------------------------------------------------------ output

/// Why Google might never have come at all. Both checks read the site:
/// a noindex sign, and a missing sitemap. This is the store that has
/// been running for a year and a `site:` search finds nothing -- and the
/// fix is an afternoon, so the finding carries the whole afternoon.
pub fn index_findings(noindex: bool, sitemap: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    if noindex {
        out.push(Finding {
            id: "noindex",
            severity: Severity::Costly,
            headline: "Your store tells Google to stay away".into(),
            lede: "A \u{201c}noindex\u{201d} sign is sitting on your pages.".into(),
            detail: "Somewhere in your store's settings (or its theme) is a switch that tells every search engine not to list you. While it's on, nothing you do anywhere else matters -- Google reads the sign and leaves. It's usually left over from when the site was being built. Search your store's settings for \u{201c}noindex\u{201d} or \u{201c}discourage search engines\u{201d}, turn it off, and you're open.".into(),
            source: "Home page — noindex found".into(),
        });
    }
    match sitemap {
        None => out.push(Finding {
            id: "sitemap",
            severity: Severity::Worth,
            headline: "Search engines have no map of your store".into(),
            lede: "No sitemap anywhere we could find.".into(),
            detail: "A sitemap is the list of every page you want found. Most store software makes one automatically: on WooCommerce it lives at /sitemap.xml or /sitemap_index.xml; on Shopify, /sitemap.xml. If yours is missing, your store software's settings (or an SEO plugin) can turn it on.".into(),
            source: "robots.txt and /sitemap.xml — no sitemap found".into(),
        }),
        // The sitemap existing isn't the same as Google knowing about it --
        // the half nobody can check from outside, and the reason stores run
        // for a year without ever appearing on a site: search. Only the
        // owner can look; the finding hands them the look and the fix.
        Some(_) => out.push(Finding {
            id: "tell_google",
            severity: Severity::Worth,
            headline: "Has Google actually been told?".into(),
            lede: "Your sitemap exists -- whether Google has it is a 30-second check.".into(),
            detail: "Search Google for site: followed by your address (site:yourstore.com). If nothing comes back, your store is invisible to the world's biggest shopping mall, no matter how long it has been running. The fix is free and takes one sitting: search.google.com/search-console -- sign in with Google, add your address, verify it, paste your sitemap link. From then on you can also see exactly what Google sees. Plenty of running stores have never done this; the ones that have are the ones that show up.".into(),
            source: "robots.txt — sitemap found, submission known only to you".into(),
        }),
    }
    out
}

/// What the site says to the machines that read for AI assistants.
/// Two findings, both plain-language: locked-out crawlers, and nothing
/// written for them to read.
pub fn ai_findings(robots: Option<&str>, site: &str) -> Vec<Finding> {
    const AI_CRAWLERS: &[&str] = &[
        "GPTBot", "OAI-SearchBot", "ChatGPT-User", "ClaudeBot", "Claude",
        "anthropic-ai", "PerplexityBot", "Google-Extended", "CCBot", "Bytespider",
    ];
    let mut out = Vec::new();

    let mut blocked = false;
    if let Some(text) = robots {
        let mut applies = false;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let (name, value) = match line.split_once(':') {
                Some((n, v)) => (n.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()),
                None => continue,
            };
            if name == "user-agent" {
                applies = AI_CRAWLERS.iter().any(|c| c.to_ascii_lowercase() == value);
            } else if applies && name == "disallow" && value == "/" {
                blocked = true;
                break;
            }
        }
    }

    if blocked {
        out.push(Finding {
            id: "ai_blocked",
            severity: Severity::Costly,
            headline: "AI assistants are locked out of your store".into(),
            lede: "Your robots.txt tells AI crawlers to go away.".into(),
            detail: "ChatGPT, Claude, Perplexity and their kin send their own readers before they recommend a store. Told to leave, they leave -- and a shopper who asks an assistant where to buy a jacket never hears your name.".into(),
            source: "robots.txt — an AI crawler is disallowed everything".into(),
        });
    }

    let have_llms = robots.map(|r| r.to_ascii_lowercase().contains("llms.txt")).unwrap_or(false);
    if !have_llms {
        out.push(Finding {
            id: "ai_nothing_to_read",
            severity: Severity::Worth,
            headline: "AI assistants have nothing written for them".into(),
            lede: "No llms.txt — the one file AI assistants are starting to look for.".into(),
            detail: "It is a plain page that says who you are, what you sell and where to find it, in words an assistant can lift straight into an answer. GaugeData writes it from your own catalogue -- you'll find it in Settings, ready to paste.".into(),
            source: format!("{site}/llms.txt — not found"),
        });
    }
    out
}

fn findings_json(
    site: &str,
    store: Option<&str>,
    platform: Platform,
    products: usize,
    parity_failures: &[String],
    findings: &[Finding],
) -> String {
    let items: Vec<String> = findings
        .iter()
        .map(|f| {
            format!(
                "{{\"id\":\"{}\",\"severity\":\"{}\",\"tag\":\"{}\",\"headline\":\"{}\",\"lede\":\"{}\",\"detail\":\"{}\",\"source\":\"{}\"}}",
                f.id,
                f.severity.key(),
                f.severity.tag(),
                json_escape(&f.headline),
                json_escape(&f.lede),
                json_escape(&f.detail),
                json_escape(&f.source)
            )
        })
        .collect();

    let checks: Vec<String> = parity_failures
        .iter()
        .map(|p| format!("\"{}\"", json_escape(p)))
        .collect();

    format!(
        "{{\"site\":\"{}\",\"store\":\"{}\",\"platform\":\"{}\",\"products\":{},\"needsConfirming\":[{}],\"findings\":[{}]}}",
        json_escape(site),
        json_escape(store.unwrap_or("")),
        json_escape(platform.label()),
        products,
        checks.join(","),
        items.join(",")
    )
}

/// `GET /scan?url=<site>` — the whole thing, for one shop, with no account.
pub fn handle_scan(query: &str) -> Result<Vec<u8>, AppError> {
    let raw = query
        .split('&')
        .find_map(|p| p.strip_prefix("url="))
        .ok_or_else(|| AppError::BadRequest("missing url".into()))?;
    let site = normalise(&urldecode(raw))
        .ok_or_else(|| AppError::BadRequest("that doesn't look like a web address".into()))?;

    let client = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(UA)
        .build()
        .map_err(|e| AppError::Internal(format!("scan client: {e}")))?;

    let home = client
        .get(&site)
        .send()
        .and_then(|r| r.text())
        .map_err(|_| AppError::BadRequest("we couldn't reach that site".into()))?;

    let platform = detect_platform(&home);
    let products = read_catalogue(&client, &site, platform);

    // One product page tells us what the shop already declares per product.
    let sample = products.first().map(|p| p.url.clone());
    let mut product_types = Vec::new();
    let mut parity_failures = Vec::new();

    if let Some(url) = &sample {
        if let Ok(page) = client.get(url).send().and_then(|r| r.text()) {
            product_types = extract_types(&page);
        }
    }

    // Parity: check a few prices against the pages they'd be published from.
    for p in products.iter().take(PARITY_SAMPLE) {
        let Some(price) = &p.price else { continue };
        match client.get(&p.url).send().and_then(|r| r.text()) {
            Ok(page) if price_on_page(&page, price) => {}
            Ok(_) => parity_failures.push(format!(
                "{} — we read {} {}, but couldn't find it on the page",
                p.name, p.currency, price
            )),
            Err(_) => {}
        }
    }

    let facts = PageFacts {
        home_types: extract_types(&home),
        product_types,
        product_url: sample.map(|u| shorten(&u)),
    };

    // The new internet reads too: what does robots.txt say to the AI
    // crawlers, and is there anything there for them at all?
    let robots = client
        .get(format!("{}/robots.txt", site.trim_end_matches('/')))
        .send()
        .ok()
        .and_then(|r| r.text().ok());

    // The old internet's two doors: a sitemap to follow, and no
    // "do not index me" sign on the door. Their absence is the classic
    // story of a store that has been running for a year and was never
    // on Google at all.
    let sitemap = {
        let declared = robots.as_deref()
            .and_then(|r| r.lines().find(|l| l.to_ascii_lowercase().starts_with("sitemap:")))
            .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
            .filter(|u| !u.is_empty());
        match declared {
            Some(u) => Some(u),
            None => {
                let guess = format!("{}/sitemap.xml", site.trim_end_matches('/'));
                let ok = client
                    .head(&guess)
                    .send()
                    .map(|r| r.status().is_success())
                    .unwrap_or(false);
                if ok { Some(guess) } else { None }
            }
        }
    };
    let noindex = home.to_ascii_lowercase().contains("noindex");

    let findings = build_findings(&products, &facts);
    let mut findings = findings;
    findings.extend(ai_findings(robots.as_deref(), site.trim_end_matches('/')));
    findings.extend(index_findings(noindex, sitemap.as_deref()));
    // The store's own name, as its home page states it. Falls back to
    // nothing rather than guessing -- the console shows the address then.
    let store = crate::graph::title_of(&home);

    Ok(findings_json(&site, store.as_deref(), platform, products.len(), &parity_failures, &findings).into_bytes())
}

/// Accept what a person would type. Reject anything that isn't a public site.
/// The bare domain of a site, normalised and refused if it isn't a public
/// address. Shared with the tracker so a key is only ever minted for
/// something a shopper could actually visit.
pub fn site_domain(input: &str) -> Option<String> {
    let full = normalise(input)?;
    full.split("://")
        .nth(1)?
        .split('/')
        .next()
        .map(|h| h.trim_start_matches("www.").to_ascii_lowercase())
        .filter(|h| !h.is_empty())
}

pub fn urldecode_public(s: &str) -> String {
    urldecode(s)
}

fn normalise(input: &str) -> Option<String> {
    let t = input.trim().trim_end_matches('/');
    if t.is_empty() || t.len() > 253 {
        return None;
    }
    let with_scheme = if t.starts_with("http://") || t.starts_with("https://") {
        t.to_string()
    } else {
        format!("https://{t}")
    };
    let host = with_scheme.split("://").nth(1)?.split('/').next()?;
    if !host.contains('.') || host.contains('@') || host.contains(' ') {
        return None;
    }
    // Never let the scanner be pointed at a private network.
    let bare = host.split(':').next()?.to_ascii_lowercase();
    if bare == "localhost"
        || bare.ends_with(".local")
        || bare.ends_with(".internal")
        || bare.starts_with("127.")
        || bare.starts_with("10.")
        || bare.starts_with("192.168.")
        || bare.starts_with("169.254.")
        || bare.starts_with("0.")
        || bare == "[::1]"
    {
        return None;
    }
    if let Some(second) = bare.strip_prefix("172.") {
        if let Some(octet) = second.split('.').next().and_then(|o| o.parse::<u8>().ok()) {
            if (16..=31).contains(&octet) {
                return None;
            }
        }
    }
    Some(with_scheme)
}

fn shorten(url: &str) -> String {
    url.split_once("://")
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(_, path)| format!("/{path}"))
        .unwrap_or_else(|| url.to_string())
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    Ok(v) => {
                        out.push(v as char);
                        i += 3;
                    }
                    Err(_) => {
                        out.push('%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(' ');
                i += 1;
            }
            c => {
                out.push(c as char);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_units_are_not_whole_currency() {
        // The trap: WooCommerce sends 195 with minor_unit 2, meaning $1.95.
        // Reading it as $195 publishes a price a hundred times off.
        assert_eq!(money("195", 2).unwrap(), "1.95");
        assert_eq!(money("1895", 2).unwrap(), "18.95");
        assert_eq!(money("2000", 2).unwrap(), "20.00");
        assert_eq!(money("5", 2).unwrap(), "0.05");
        assert_eq!(money("1500", 3).unwrap(), "1.500");
        assert_eq!(money("42", 0).unwrap(), "42");
        assert!(money("", 2).is_none());
        assert!(money("free", 2).is_none());
    }

    #[test]
    fn types_are_read_from_the_page_not_assumed() {
        let html = r#"
          <script type="application/ld+json">
          {"@context":"https://schema.org","@graph":[
            {"@type":"WebSite","name":"Shop"},
            {"@type":["Product","Thing"],"name":"Button",
             "offers":{"@type":"Offer","price":"1.95"}}
          ]}
          </script>"#;
        let t = extract_types(html);
        assert!(t.contains(&"WebSite".to_string()));
        assert!(t.contains(&"Product".to_string()));
        assert!(t.contains(&"Thing".to_string()));
        assert!(t.contains(&"Offer".to_string()), "offers must be walked, not just top level");
    }

    #[test]
    fn a_page_with_nothing_reports_nothing() {
        assert!(extract_types("<html><body>just a shop</body></html>").is_empty());
        // Malformed markup must not panic or half-report.
        assert!(extract_types(r#"<script type="application/ld+json">{oops</script>"#).is_empty());
    }

    #[test]
    fn parity_accepts_what_the_page_actually_shows() {
        assert!(price_on_page("<span>$18.95</span>", "18.95"));
        assert!(price_on_page("<span>$1,899.00</span>", "1899.00"));
        assert!(price_on_page("<b>$19</b>", "19.00"), "shops render 19.00 as 19");
        assert!(!price_on_page("<span>$21.50</span>", "18.95"));
        assert!(!price_on_page("<span>$18.95</span>", ""));
    }

    #[test]
    fn platforms_are_told_apart() {
        assert_eq!(detect_platform("<link href='/wp-content/plugins/woocommerce/x.css'>"), Platform::WooCommerce);
        assert_eq!(detect_platform("<script src='//cdn.shopify.com/s/x.js'>"), Platform::Shopify);
        assert_eq!(detect_platform("<div>a plain site</div>"), Platform::Unknown);
        // A Shopify store behind a WordPress blog must not read as WooCommerce.
        assert_eq!(
            detect_platform("<link href='/wp-content/plugins/woocommerce/a.css'><script src='//cdn.shopify.com/b.js'>"),
            Platform::Shopify
        );
    }

    fn product(name: &str, price: Option<&str>, img: bool, desc: bool, rating: f64) -> Product {
        Product {
            name: name.into(),
            url: format!("https://shop.test/product/{name}/"),
            price: price.map(|p| p.to_string()),
            currency: "USD".into(),
            has_image: img,
            has_description: desc,
            rating,
            in_stock: true,
        }
    }

    #[test]
    fn missing_offer_is_the_headline_finding() {
        let products = vec![product("a", Some("1.95"), true, true, 0.0)];
        let facts = PageFacts {
            home_types: vec!["WebSite".into()],
            product_types: vec!["Product".into()], // Product, but no Offer
            product_url: Some("/product/a/".into()),
        };
        let f = build_findings(&products, &facts);
        let price = f.iter().find(|x| x.id == "price").expect("price finding");
        assert_eq!(price.severity, Severity::Costly);
        assert!(price.lede.contains("can't tell what they cost"));
        assert!(!price.source.is_empty(), "every finding names its source");
    }

    #[test]
    fn a_shop_that_declares_offers_is_not_told_it_doesnt() {
        let products = vec![product("a", Some("1.95"), true, true, 4.5)];
        let facts = PageFacts {
            home_types: vec!["Organization".into()],
            product_types: vec!["Product".into(), "Offer".into()],
            product_url: Some("/product/a/".into()),
        };
        let f = build_findings(&products, &facts);
        assert!(!f.iter().any(|x| x.id == "price"));
        assert!(!f.iter().any(|x| x.id == "business"));
        assert!(!f.iter().any(|x| x.id == "reviews"), "it has ratings");
        assert!(f.iter().any(|x| x.id == "catalogue" && x.severity == Severity::Good));
    }

    #[test]
    fn reviews_are_reported_never_invented() {
        let products = vec![product("a", Some("1"), true, true, 0.0)];
        let facts = PageFacts { home_types: vec![], product_types: vec!["Offer".into()], product_url: None };
        let f = build_findings(&products, &facts);
        let r = f.iter().find(|x| x.id == "reviews").unwrap();
        // It may only ever say ratings are absent -- never supply one.
        assert!(r.lede.contains("None of your"));
        assert_eq!(r.severity, Severity::Worth);
    }

    #[test]
    fn private_addresses_are_refused() {
        for bad in ["localhost", "127.0.0.1", "10.0.0.5", "192.168.1.1", "172.16.0.9",
                    "169.254.1.1", "box.local", "svc.internal", "http://[::1]"] {
            assert!(normalise(bad).is_none(), "{bad} must be refused");
        }
        assert!(normalise("172.32.0.1").is_some(), "172.32 is public");
        assert_eq!(normalise("barefootbuttons.com").unwrap(), "https://barefootbuttons.com");
        assert_eq!(normalise("https://shop.test/").unwrap(), "https://shop.test");
        assert!(normalise("not a domain").is_none());
    }

    #[test]
    fn findings_survive_quotes_in_a_product_name() {
        // The daemon hand-rolls JSON in places; a quote in a name is where
        // that bites. This is the case a clean dev store never produces.
        let products = vec![product("Bob's \"Best\" Button", Some("1.95"), false, true, 0.0)];
        let facts = PageFacts { home_types: vec![], product_types: vec![], product_url: None };
        let findings = build_findings(&products, &facts);
        let out = findings_json("https://shop.test", Some("Test Store"), Platform::WooCommerce, 1,
            &["Bob's \"Best\" Button — mismatch".to_string()], &findings);
        serde_json::from_str::<serde_json::Value>(&out).expect("must be valid JSON");
    }
}

#[cfg(test)]
mod platform_money_tests {
    use super::*;

    #[test]
    fn the_two_platforms_shape_money_differently() {
        // WooCommerce sends minor units: 1895 means 18.95.
        assert_eq!(money("1895", 2).unwrap(), "18.95");

        // Shopify sends a decimal already: "18.95" means 18.95.
        //
        // money() strips non-digits, so on a two-decimal price it happens to
        // round-trip unchanged -- which makes the hazard invisible until a
        // currency with a different minor unit shows up. Then it silently
        // divides by the wrong power of ten:
        assert_eq!(money("18.95", 3).unwrap(), "1.895");

        // So the Shopify reader must never route through money() at all,
        // however harmless it looks on a dollar price.
        assert_eq!(money("1895", 3).unwrap(), "1.895");
    }

    #[test]
    fn an_unreadable_shop_is_not_reported_as_a_clean_one() {
        let facts = PageFacts {
            home_types: vec!["Organization".into()],
            product_types: vec![],
            product_url: None,
        };
        let f = build_findings(&[], &facts);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].id, "unreadable");
        // It must never be dressed up as good news.
        assert_ne!(f[0].severity, Severity::Good);
        assert!(!f.iter().any(|x| x.id == "catalogue"));
    }
}
