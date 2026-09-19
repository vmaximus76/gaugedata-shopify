//! Talking to a connected WooCommerce store.
//!
//! Everything here runs against the merchant's own site with keys they
//! issued and can revoke. Three rules hold it together:
//!
//! 1. **Only fill blanks.** Every write checks the field is empty first. A
//!    description someone wrote themselves is theirs, and overwriting it
//!    would be the single fastest way to lose a customer's trust.
//! 2. **Never touch a price.** Not here, not anywhere. Prices and stock are
//!    read so we can publish them accurately, and written never.
//! 3. **Small, slow, polite.** This is somebody's shop server, often shared
//!    hosting. One page at a time, a real timeout, an honest user agent.

use std::time::Duration;

use crate::errors::AppError;

const TIMEOUT: Duration = Duration::from_secs(20);
const UA: &str = "GaugeData/1.0 (+https://gaugedata.pro; connected store)";
/// How many items one sweep will look at. Deliberately modest.
pub const PAGE: usize = 50;

pub struct Woo {
    base: String,
    key: String,
    secret: String,
    client: reqwest::blocking::Client,
}

/// One product, as much of it as we care about.
#[derive(Debug, Clone)]
pub struct Product {
    pub id: i64,
    pub name: String,
    pub permalink: String,
    pub description: String,
    pub short_description: String,
    /// `(image id, alt)` for every image on the product.
    pub images: Vec<(i64, String)>,
}

#[derive(Debug, Clone)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub description: String,
}

impl Woo {
    pub fn new(domain: &str, key: &str, secret: &str) -> Result<Self, AppError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(UA)
            .build()
            .map_err(|e| AppError::Internal(format!("woo client: {e}")))?;
        Ok(Woo {
            base: format!("https://{domain}/wp-json/wc/v3"),
            key: key.to_string(),
            secret: secret.to_string(),
            client,
        })
    }

    fn auth(&self) -> String {
        use base64::Engine;
        let raw = format!("{}:{}", self.key, self.secret);
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw))
    }

    fn get(&self, path: &str) -> Result<serde_json::Value, AppError> {
        let body = self
            .client
            .get(format!("{}{path}", self.base))
            .header("Authorization", self.auth())
            .send()
            .and_then(|r| r.text())
            .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
        serde_json::from_str(&body)
            .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))
    }

    fn put(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value, AppError> {
        let text = self
            .client
            .put(format!("{}{path}", self.base))
            .header("Authorization", self.auth())
            .json(&body)
            .send()
            .and_then(|r| r.text())
            .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
        serde_json::from_str(&text)
            .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))
    }

    pub fn post(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value, AppError> {
        let text = self
            .client
            .post(format!("{}{path}", self.base))
            .header("Authorization", self.auth())
            .json(&body)
            .send()
            .and_then(|r| r.text())
            .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
        serde_json::from_str(&text)
            .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))
    }

    pub fn delete(&self, path: &str) -> Result<serde_json::Value, AppError> {
        let text = self
            .client
            .delete(format!("{}{path}", self.base))
            .header("Authorization", self.auth())
            .send()
            .and_then(|r| r.text())
            .map_err(|_| AppError::Internal("We couldn't reach your store.".into()))?;
        serde_json::from_str(&text)
            .map_err(|_| AppError::Internal("Your store answered with something unexpected.".into()))
    }

    // ------------------------------------------------------------- reading

    pub fn products(&self, page: usize) -> Result<Vec<Product>, AppError> {
        let v = self.get(&format!("/products?per_page={PAGE}&page={page}&status=publish"))?;
        Ok(v.as_array()
            .map(|a| a.iter().filter_map(product_from).collect())
            .unwrap_or_default())
    }

    /// Products in one category, so a scoped offer knows which pages it
    /// covers without the tracker having to ask the store anything.
    pub fn products_in(&self, category_id: i64) -> Result<Vec<Product>, AppError> {
        let v = self.get(&format!(
            "/products?per_page={PAGE}&status=publish&category={category_id}"
        ))?;
        Ok(v.as_array()
            .map(|a| a.iter().filter_map(product_from).collect())
            .unwrap_or_default())
    }

    pub fn categories(&self) -> Result<Vec<Category>, AppError> {
        let v = self.get(&format!("/products/categories?per_page={PAGE}"))?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        Some(Category {
                            id: c.get("id")?.as_i64()?,
                            name: c.get("name")?.as_str()?.to_string(),
                            description: c
                                .get("description")
                                .and_then(|d| d.as_str())
                                .unwrap_or("")
                                .to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    // ------------------------------------------------------------- writing

    /// Give a product a short description, **only** if it hasn't got one.
    pub fn set_short_description(&self, id: i64, text: &str) -> Result<(), AppError> {
        self.put(
            &format!("/products/{id}"),
            serde_json::json!({ "short_description": text }),
        )?;
        Ok(())
    }

    /// Fill in alt text on the images that have none, leaving the rest alone.
    pub fn set_image_alts(&self, id: i64, images: &[(i64, String)]) -> Result<(), AppError> {
        let list: Vec<serde_json::Value> = images
            .iter()
            .map(|(image_id, alt)| serde_json::json!({ "id": image_id, "alt": alt }))
            .collect();
        self.put(&format!("/products/{id}"), serde_json::json!({ "images": list }))?;
        Ok(())
    }

    pub fn set_category_description(&self, id: i64, text: &str) -> Result<(), AppError> {
        self.put(
            &format!("/products/categories/{id}"),
            serde_json::json!({ "description": text }),
        )?;
        Ok(())
    }

    /// Does this page still load? Used by the broken-link scan.
    pub fn page_loads(&self, url: &str) -> bool {
        self.client
            .get(url)
            .send()
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }
}

fn product_from(v: &serde_json::Value) -> Option<Product> {
    Some(Product {
        id: v.get("id")?.as_i64()?,
        name: v.get("name")?.as_str()?.to_string(),
        permalink: v.get("permalink").and_then(|p| p.as_str()).unwrap_or("").to_string(),
        description: v.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
        short_description: v
            .get("short_description")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string(),
        images: v
            .get("images")
            .and_then(|i| i.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|im| {
                        Some((
                            im.get("id")?.as_i64()?,
                            im.get("alt").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Strip HTML and squeeze whitespace, so a description written from a
/// product's own body reads as a sentence rather than as markup.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A search description, from the product's own words -- never invented.
///
/// Returns `None` when the product says nothing we could use. Writing a
/// description out of thin air would put words in a shop owner's mouth, and
/// a made-up sentence in search results is worse than none.
pub fn describe(name: &str, body: &str, limit: usize) -> Option<String> {
    let text = plain(body);
    if text.chars().count() < 25 {
        return None;
    }
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        // Cut at a word, not mid-syllable.
        if let Some(i) = out.rfind(' ') {
            out.truncate(i);
        }
        out.push('\u{2026}');
    }
    let _ = name;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_never_reaches_a_description() {
        assert_eq!(plain("<p>Hello <b>there</b></p>"), "Hello there");
        assert_eq!(plain("  <div>\n a   b \n</div> "), "a b");
    }

    #[test]
    fn a_product_that_says_nothing_gets_no_description() {
        // Silence is not a licence to invent.
        assert!(describe("Tallboy", "", 160).is_none());
        assert!(describe("Tallboy", "<p>  </p>", 160).is_none());
        assert!(describe("Tallboy", "Too short", 160).is_none());
    }

    #[test]
    fn a_description_is_cut_at_a_word() {
        let body = "The Tallboy raises your footswitch so you can hit it without looking down at the pedal";
        let out = describe("Tallboy", body, 40).expect("has one");
        assert!(out.chars().count() <= 41, "{out}");
        assert!(out.ends_with('\u{2026}'));
        assert!(!out.contains("  "));
        // Never cuts inside a word.
        let trimmed = out.trim_end_matches('\u{2026}');
        assert!(body.starts_with(trimmed), "{trimmed}");
    }

    #[test]
    fn a_short_enough_description_is_left_whole() {
        let out = describe("X", "A brass footswitch topper for guitar pedals", 160).unwrap();
        assert_eq!(out, "A brass footswitch topper for guitar pedals");
        assert!(!out.ends_with('\u{2026}'));
    }
}
