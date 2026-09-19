//! One store, whichever cart it runs on.
//!
//! Scout and the discount both need the same handful of things -- read the
//! products, fill a blank description, fill a blank alt text, make a coupon.
//! What those *are* is completely different per cart, so each one here does
//! it the way its own platform actually works:
//!
//! | | description | image alt | coupon |
//! |---|---|---|---|
//! | WooCommerce | `short_description` | `images[].alt` | `/coupons` |
//! | Shopify | `global.description_tag` metafield | `images[].alt` | price rule + discount code |
//! | BigCommerce | `meta_description` | image `description` | `/v2/coupons` |
//! | Squarespace | read only | read only | read only |
//!
//! The one rule they share: **blanks only, and never a price.** A description
//! someone wrote is theirs, and nothing here may change what anything costs.

use crate::errors::AppError;
use crate::woo_client::{Category, Product, Woo};

pub enum Store {
    Woo(Woo),
    Shopify { domain: String, token: String, client: reqwest::blocking::Client },
    Big { hash: String, token: String, site_domain: String, client: reqwest::blocking::Client },
    /// Squarespace lets us look and not touch. Kept as its own case so the
    /// console can say why rather than failing at the moment of writing.
    ReadOnly { platform: String },
}

fn client() -> Result<reqwest::blocking::Client, AppError> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("GaugeData/1.0 (+https://gaugedata.pro; connected store)")
        .build()
        .map_err(|e| AppError::Internal(format!("store client: {e}")))
}

/// Shopify's API version. Pinned, because an unpinned version is a promise
/// that someone else's release schedule can break on a Tuesday.
const SHOPIFY_API: &str = "2026-07";

impl Store {
    pub fn open(platform: &str, domain: &str, a: &str, b: &str) -> Result<Store, AppError> {
        match platform {
            "WooCommerce" => Ok(Store::Woo(Woo::new(domain, a, b)?)),
            // `a`, when set, is the store's myshopify admin host -- the admin
            // API does not answer on a custom storefront domain.
            "Shopify" => Ok(Store::Shopify {
                domain: if a.trim().is_empty() { domain.to_string() } else { a.trim().to_string() },
                token: b.to_string(),
                client: client()?,
            }),
            "BigCommerce" => Ok(Store::Big {
                hash: a.to_string(),
                token: b.to_string(),
                site_domain: domain.to_string(),
                client: client()?,
            }),
            other => Ok(Store::ReadOnly { platform: other.to_string() }),
        }
    }

    pub fn can_write(&self) -> bool {
        !matches!(self, Store::ReadOnly { .. })
    }

    fn no_writing(&self) -> AppError {
        match self {
            Store::ReadOnly { platform } => AppError::BadRequest(format!(
                "{platform} only lets us read, so we can tell you what's missing but can't fix it there."
            )),
            _ => AppError::Internal("unreachable".into()),
        }
    }

    // ------------------------------------------------------------- reading

    pub fn products(&self) -> Result<Vec<Product>, AppError> {
        match self {
            Store::Woo(w) => w.products(1),

            Store::Shopify { domain, token, client } => {
                // Three pages of 250: small stores in one request, big ones
                // in three, and everything past that waits for v2 rather
                // than hanging a console poll.
                //
                // products.json no longer accepts a `page` number -- Shopify
                // rejects it outright on current API versions -- so paging
                // past the first request means following the cursor it
                // hands back in the `Link` response header instead.
                let mut all: Vec<Product> = Vec::new();
                let mut url = format!("https://{domain}/admin/api/{SHOPIFY_API}/products.json?limit=250");
                for _ in 0..3 {
                    let resp = client
                        .get(&url)
                        .header("X-Shopify-Access-Token", token)
                        .send()
                        .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                    let status = resp.status();
                    let next_url = next_page_url(resp.headers());
                    let body = resp
                        .text()
                        .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                    let v: serde_json::Value = serde_json::from_str(&body)
                        .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))?;
                    // A missing "products" key on a non-2xx response is Shopify
                    // rejecting the call (bad/insufficient scope, expired
                    // token, etc) -- that must never be read as "no products".
                    if !status.is_success() {
                        let reason = v["errors"].to_string();
                        return Err(AppError::Internal(format!(
                            "Shopify rejected the product list ({status}): {reason}"
                        )));
                    }
                    let batch: Vec<Product> = v["products"].as_array().map(|a| {
                        a.iter()
                            .filter_map(shopify_product)
                            .map(|mut p| {
                                // Shopify hands back a bare handle; everything
                                // downstream -- the broken-link check, the
                                // console's product links -- needs a URL that
                                // names the store.
                                if p.permalink.starts_with('/') {
                                    p.permalink = format!("https://{}{}", domain, p.permalink);
                                }
                                p
                            })
                            .collect()
                    }).unwrap_or_default();
                    all.extend(batch);
                    match next_url {
                        Some(next) => url = next,
                        None => break,
                    }
                }
                Ok(all)
            }

            Store::Big { hash, token, site_domain, client } => {
                let body = client
                    .get(format!("https://api.bigcommerce.com/stores/{hash}/v3/catalog/products?limit=50&include=images"))
                    .header("X-Auth-Token", token)
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let v: serde_json::Value = serde_json::from_str(&body)
                    .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))?;
                Ok(v["data"].as_array().map(|a| {
                    a.iter()
                        .filter_map(big_product)
                        .map(|mut p| {
                            // BigCommerce custom URLs are store-relative too.
                            if p.permalink.starts_with('/') {
                                p.permalink = format!("https://{}{}", site_domain, p.permalink);
                            }
                            p
                        })
                        .collect()
                }).unwrap_or_default())
            }

            Store::ReadOnly { .. } => Ok(Vec::new()),
        }
    }

    pub fn categories(&self) -> Result<Vec<Category>, AppError> {
        match self {
            Store::Woo(w) => w.categories(),

            // Shopify calls them collections, and keeps the two kinds apart.
            Store::Shopify { domain, token, client } => {
                let body = client
                    .get(format!("https://{domain}/admin/api/{SHOPIFY_API}/custom_collections.json?limit=250"))
                    .header("X-Shopify-Access-Token", token)
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                Ok(v["custom_collections"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| {
                                Some(Category {
                                    id: c["id"].as_i64()?,
                                    name: c["title"].as_str()?.to_string(),
                                    description: c["body_html"].as_str().unwrap_or("").to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default())
            }

            Store::Big { hash, token, site_domain: _, client } => {
                let body = client
                    .get(format!("https://api.bigcommerce.com/stores/{hash}/v3/catalog/categories?limit=250"))
                    .header("X-Auth-Token", token)
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                Ok(v["data"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| {
                                Some(Category {
                                    id: c["id"].as_i64()?,
                                    name: c["name"].as_str()?.to_string(),
                                    description: c["meta_description"].as_str().unwrap_or("").to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default())
            }

            Store::ReadOnly { .. } => Ok(Vec::new()),
        }
    }

    // ------------------------------------------------------------- writing

    /// The search description, wherever this cart keeps it.
    pub fn set_description(&self, id: i64, text: &str) -> Result<(), AppError> {
        match self {
            Store::Woo(w) => w.set_short_description(id, text),

            // Shopify keeps the meta description in a metafield, not on the
            // product -- `body_html` is the page copy and is not ours to touch.
            Store::Shopify { domain, token, client } => {
                let body = serde_json::json!({ "product": { "id": id, "metafields": [{
                    "namespace": "global", "key": "description_tag",
                    "type": "single_line_text_field", "value": text
                }]}});
                client
                    .put(format!("https://{domain}/admin/api/{SHOPIFY_API}/products/{id}.json"))
                    .header("X-Shopify-Access-Token", token)
                    .json(&body)
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }

            Store::Big { hash, token, site_domain: _, client } => {
                client
                    .put(format!("https://api.bigcommerce.com/stores/{hash}/v3/catalog/products/{id}"))
                    .header("X-Auth-Token", token)
                    .json(&serde_json::json!({ "meta_description": text }))
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }

            Store::ReadOnly { .. } => Err(self.no_writing()),
        }
    }

    /// Alt text on the images that have none.
    pub fn set_image_alts(&self, id: i64, images: &[(i64, String)]) -> Result<(), AppError> {
        match self {
            Store::Woo(w) => w.set_image_alts(id, images),

            Store::Shopify { domain, token, client } => {
                let list: Vec<serde_json::Value> = images
                    .iter()
                    .map(|(image_id, alt)| serde_json::json!({ "id": image_id, "alt": alt }))
                    .collect();
                client
                    .put(format!("https://{domain}/admin/api/{SHOPIFY_API}/products/{id}.json"))
                    .header("X-Shopify-Access-Token", token)
                    .json(&serde_json::json!({ "product": { "id": id, "images": list } }))
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }

            // BigCommerce has no alt field: `description` is what carries an
            // image's text, and it's what their storefront renders as alt.
            Store::Big { hash, token, site_domain: _, client } => {
                for (image_id, alt) in images {
                    client
                        .put(format!(
                            "https://api.bigcommerce.com/stores/{hash}/v3/catalog/products/{id}/images/{image_id}"
                        ))
                        .header("X-Auth-Token", token)
                        .json(&serde_json::json!({ "description": alt }))
                        .send()
                        .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                }
                Ok(())
            }

            Store::ReadOnly { .. } => Err(self.no_writing()),
        }
    }

    pub fn set_category_description(&self, id: i64, text: &str) -> Result<(), AppError> {
        match self {
            Store::Woo(w) => w.set_category_description(id, text),
            Store::Shopify { domain, token, client } => {
                client
                    .put(format!("https://{domain}/admin/api/{SHOPIFY_API}/custom_collections/{id}.json"))
                    .header("X-Shopify-Access-Token", token)
                    .json(&serde_json::json!({ "custom_collection": { "id": id, "body_html": text } }))
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }
            Store::Big { hash, token, site_domain: _, client } => {
                client
                    .put(format!("https://api.bigcommerce.com/stores/{hash}/v3/catalog/categories/{id}"))
                    .header("X-Auth-Token", token)
                    .json(&serde_json::json!({ "meta_description": text }))
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }
            Store::ReadOnly { .. } => Err(self.no_writing()),
        }
    }

    pub fn page_loads(&self, url: &str) -> bool {
        match self {
            Store::Woo(w) => w.page_loads(url),
            Store::Shopify { client, .. } | Store::Big { client, .. } => client
                .get(url)
                .send()
                .map(|r| r.status().is_success())
                .unwrap_or(false),
            Store::ReadOnly { .. } => true,
        }
    }

    // ------------------------------------------------------------- coupons

    /// Make a real discount code. Returns the cart's own id for it, so
    /// stopping the offer can delete the actual thing rather than just
    /// hiding the banner.
    pub fn create_coupon(&self, c: &NewCoupon) -> Result<i64, AppError> {
        match self {
            Store::Woo(w) => {
                let mut body = serde_json::json!({
                    "code": c.code,
                    "discount_type": c.kind,
                    "amount": c.amount,
                    "date_expires": c.expires,
                    "individual_use": true,
                    "free_shipping": c.free_shipping,
                    "exclude_sale_items": c.exclude_sale,
                    "description": format!("GaugeData: {}", c.headline),
                });
                if c.once_per_customer { body["usage_limit_per_user"] = serde_json::json!(1); }
                if !c.minimum.is_empty() { body["minimum_amount"] = serde_json::json!(c.minimum); }
                if let Some(ids) = &c.product_ids { body["product_ids"] = serde_json::json!(ids); }
                if let Some(ids) = &c.category_ids { body["product_categories"] = serde_json::json!(ids); }

                let made = w.post("/coupons", body)?;
                made["id"].as_i64().ok_or_else(|| stripe_ish_error(&made))
            }

            // Shopify needs two calls: a price rule that says what the
            // discount is, then a code that points at it.
            Store::Shopify { domain, token, client } => {
                let value = if c.kind == "percent" {
                    format!("-{}", c.amount)
                } else {
                    format!("-{}", c.amount)
                };
                let rule = serde_json::json!({ "price_rule": {
                    "title": c.code,
                    "target_type": "line_item",
                    "target_selection": if c.product_ids.is_some() || c.category_ids.is_some() { "entitled" } else { "all" },
                    "allocation_method": "across",
                    "value_type": if c.kind == "percent" { "percentage" } else { "fixed_amount" },
                    "value": value,
                    "customer_selection": "all",
                    "starts_at": chrono_now(),
                    "ends_at": c.expires,
                    "entitled_product_ids": c.product_ids.clone().unwrap_or_default(),
                    "entitled_collection_ids": c.category_ids.clone().unwrap_or_default(),
                }});
                let made = client
                    .post(format!("https://{domain}/admin/api/{SHOPIFY_API}/price_rules.json"))
                    .header("X-Shopify-Access-Token", token)
                    .json(&rule)
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let v: serde_json::Value = serde_json::from_str(&made).unwrap_or_default();
                let rule_id = v["price_rule"]["id"]
                    .as_i64()
                    .ok_or_else(|| stripe_ish_error(&v))?;

                let code = client
                    .post(format!("https://{domain}/admin/api/{SHOPIFY_API}/price_rules/{rule_id}/discount_codes.json"))
                    .header("X-Shopify-Access-Token", token)
                    .json(&serde_json::json!({ "discount_code": { "code": c.code } }))
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let cv: serde_json::Value = serde_json::from_str(&code).unwrap_or_default();
                if cv["discount_code"]["id"].as_i64().is_none() {
                    return Err(stripe_ish_error(&cv));
                }
                // The rule is the thing to delete later; the code hangs off it.
                Ok(rule_id)
            }

            // BigCommerce coupons are still a v2 endpoint.
            Store::Big { hash, token, site_domain: _, client } => {
                let body = serde_json::json!({
                    "name": c.headline,
                    "code": c.code,
                    "type": if c.kind == "percent" { "per_total_discount" } else { "per_total_discount" },
                    "amount": c.amount,
                    "enabled": true,
                    "applies_to": { "entity": "products", "ids": c.product_ids.clone().unwrap_or_default() },
                    "min_purchase": if c.minimum.is_empty() { "0".to_string() } else { c.minimum.clone() },
                    "expires": c.expires,
                });
                let made = client
                    .post(format!("https://api.bigcommerce.com/stores/{hash}/v2/coupons"))
                    .header("X-Auth-Token", token)
                    .json(&body)
                    .send()
                    .and_then(|r| r.text())
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                let v: serde_json::Value = serde_json::from_str(&made).unwrap_or_default();
                v["id"].as_i64().ok_or_else(|| stripe_ish_error(&v))
            }

            Store::ReadOnly { .. } => Err(self.no_writing()),
        }
    }

    /// Delete it for real. A code that outlives its banner is the one thing
    /// worse than no banner.
    pub fn delete_coupon(&self, id: i64) -> Result<(), AppError> {
        match self {
            Store::Woo(w) => { w.delete(&format!("/coupons/{id}?force=true"))?; Ok(()) }
            Store::Shopify { domain, token, client } => {
                client
                    .delete(format!("https://{domain}/admin/api/{SHOPIFY_API}/price_rules/{id}.json"))
                    .header("X-Shopify-Access-Token", token)
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }
            Store::Big { hash, token, site_domain: _, client } => {
                client
                    .delete(format!("https://api.bigcommerce.com/stores/{hash}/v2/coupons/{id}"))
                    .header("X-Auth-Token", token)
                    .send()
                    .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
                Ok(())
            }
            Store::ReadOnly { .. } => Err(self.no_writing()),
        }
    }
}

/// Everything a coupon needs, in the words we use rather than any one cart's.
pub struct NewCoupon {
    pub code: String,
    pub headline: String,
    /// `percent`, `fixed_cart` or `fixed_product`.
    pub kind: String,
    pub amount: String,
    pub expires: String,
    pub minimum: String,
    pub free_shipping: bool,
    pub once_per_customer: bool,
    pub exclude_sale: bool,
    pub product_ids: Option<Vec<i64>>,
    pub category_ids: Option<Vec<i64>>,
}

/// Pull the store's own complaint out of whatever shape it sent it in, so the
/// owner reads what their store said rather than "something went wrong".
fn stripe_ish_error(v: &serde_json::Value) -> AppError {
    let why = v["message"]
        .as_str()
        .or_else(|| v["errors"].as_str())
        .or_else(|| v["error"].as_str())
        .or_else(|| v["errors"][0]["message"].as_str())
        .unwrap_or("your store wouldn't create the code");
    AppError::BadRequest(format!("Your store wouldn't create it: {why}"))
}

fn chrono_now() -> String {
    crate::offers::iso_day(crate::telemetry::now_millis())
}

/// Shopify's cursor-pagination `Link` header looks like:
/// `<https://x.myshopify.com/admin/api/2026-07/products.json?limit=250&page_info=abc>; rel="next"`
/// -- possibly alongside a `rel="previous"` entry. Pull out the `next` URL,
/// if there is one.
fn next_page_url(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let link = headers.get("Link")?.to_str().ok()?;
    link.split(',').find_map(|part| {
        let (url_part, rel_part) = part.split_once(';')?;
        if !rel_part.contains("rel=\"next\"") {
            return None;
        }
        let url = url_part.trim().trim_start_matches('<').trim_end_matches('>');
        Some(url.to_string())
    })
}

fn shopify_product(v: &serde_json::Value) -> Option<Product> {
    Some(Product {
        id: v["id"].as_i64()?,
        name: v["title"].as_str()?.to_string(),
        permalink: v["handle"].as_str().map(|h| format!("/products/{h}")).unwrap_or_default(),
        description: v["body_html"].as_str().unwrap_or("").to_string(),
        // Shopify keeps the search description in a metafield, so an empty
        // one here means "not set" and is exactly what Scout fills.
        short_description: String::new(),
        images: v["images"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|im| Some((im["id"].as_i64()?, im["alt"].as_str().unwrap_or("").to_string())))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn big_product(v: &serde_json::Value) -> Option<Product> {
    Some(Product {
        id: v["id"].as_i64()?,
        name: v["name"].as_str()?.to_string(),
        permalink: v["custom_url"]["url"].as_str().unwrap_or("").to_string(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        short_description: v["meta_description"].as_str().unwrap_or("").to_string(),
        images: v["images"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|im| Some((im["id"].as_i64()?, im["description"].as_str().unwrap_or("").to_string())))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cart_we_offer_opens_something_that_can_write() {
        for p in ["WooCommerce", "Shopify", "BigCommerce"] {
            let st = Store::open(p, "shop.test", "a", "b").expect("opens");
            assert!(st.can_write(), "{p} should be writable");
        }
    }

    #[test]
    fn a_read_only_cart_refuses_in_words_a_person_can_act_on() {
        let st = Store::open("Squarespace", "shop.test", "", "k").unwrap();
        assert!(!st.can_write());
        let said = format!("{}", st.set_description(1, "x").unwrap_err());
        assert!(said.contains("Squarespace"), "{said}");
        assert!(said.contains("can't fix it"), "{said}");
    }

    #[test]
    fn a_cart_we_have_never_heard_of_is_read_only_not_a_crash() {
        let st = Store::open("Magento", "shop.test", "a", "b").unwrap();
        assert!(!st.can_write());
        assert!(st.products().unwrap().is_empty());
    }

    #[test]
    fn the_store_error_is_the_stores_own_words() {
        let v = serde_json::json!({"message": "coupon code already exists"});
        let said = format!("{}", stripe_ish_error(&v));
        assert!(said.contains("coupon code already exists"), "{said}");
        // And the nested shape BigCommerce uses.
        let v2 = serde_json::json!({"errors": [{"message": "invalid amount"}]});
        assert!(format!("{}", stripe_ish_error(&v2)).contains("invalid amount"));
    }
}
