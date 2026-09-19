//! Live Scout, for a connected store.
//!
//! The same four jobs the Shopify side does, against WooCommerce: fill in
//! missing product descriptions, missing image alt text, missing category
//! descriptions, and check the product pages still load.
//!
//! What governs all of it:
//!
//! - **Blanks only.** Every job reads the field first and skips anything that
//!   already has words in it. Scout fills gaps; it never edits someone's
//!   writing.
//! - **Nothing invented.** A description is written from the product's *own*
//!   body text. A product that says nothing gets nothing, and goes on the
//!   review list for the owner instead.
//! - **Never a price.** No job here touches a price, a discount or stock.
//! - **Ask first means ask.** With it on, nothing is written at all: every
//!   change Scout would have made is put on the review list to approve.
//! - **Everything is logged.** The owner can read exactly what changed on
//!   their store and when.

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::telemetry::now_millis;
use crate::store::Store;
use crate::woo_client::describe;

/// How long a description may be. Google truncates around here, and a
/// description that gets cut off mid-sentence reads worse than a short one.
const DESCRIPTION_LIMIT: usize = 160;
/// Product pages checked per link scan. Someone's shop server, once a day.
const LINKS_PER_SCAN: usize = 15;

#[derive(Debug)]
pub struct Ran {
    pub descriptions: usize,
    pub alts: usize,
    pub categories: usize,
    pub broken: usize,
    /// Set when "ask me first" is on: counted, not done.
    pub proposed: usize,
}

/// Run whatever is switched on, once, for one store.
pub fn run(db: &Db, config: &Config, site_id: i64, domain: &str) -> Result<Ran, AppError> {
    crate::platform_connect::ensure_fresh_shopify(db, config, site_id)?;
    let Some((platform, a, b, _, _)) = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::BadRequest(
            "Connect your store first — Scout can't change anything it can't reach.".into(),
        ));
    };

    let (ask_first, fill_seo, fill_alt, fill_coll, scan_links) = db
        .scout_settings(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Whatever cart they're on. Each does these jobs its own way; Scout
    // doesn't need to know which.
    let store = Store::open(&platform, domain, &a, &b)?;
    if !store.can_write() {
        return Err(AppError::BadRequest(format!(
            "{platform} only lets us read, so Scout can tell you what's missing but can't fix it there."
        )));
    }
    let now = now_millis();
    let mut ran = Ran { descriptions: 0, alts: 0, categories: 0, broken: 0, proposed: 0 };
    // Pages Scout changed, for the re-crawl ask at the end.
    let mut fixed: Vec<String> = Vec::new();

    let products = store.products()?;

    // ---- descriptions, blanks only, from the product's own words ----
    if fill_seo {
        for p in &products {
            if !p.short_description.trim().is_empty() {
                continue;
            }
            let Some(text) = describe(&p.name, &p.description, DESCRIPTION_LIMIT) else {
                db.add_review(
                    site_id,
                    "needs_words",
                    &format!("“{}” has nothing to write a description from", p.name),
                    Some("This product's page has no text of its own, so anything we wrote would be invented. A sentence or two on the product page is all it needs."),
                    Some(&p.id.to_string()),
                    now,
                ).ok();
                continue;
            };
            if ask_first {
                db.add_review(
                    site_id,
                    "approve_seo",
                    &format!("Write a search description for “{}”", p.name),
                    Some(&text),
                    Some(&p.id.to_string()),
                    now,
                ).ok();
                ran.proposed += 1;
                continue;
            }
            store.set_description(p.id, &text)?;
            ran.descriptions += 1;
            fixed.push(p.permalink.clone());
        }
        if ran.descriptions > 0 {
            db.log_action(site_id, "Scout",
                &format!("Wrote a search description for {} product(s) that had none", ran.descriptions),
                None, now).ok();
            ask_recrawl(db, site_id, domain, &fixed);
        }
    }

    // ---- alt text, blanks only, from the product name ----
    if fill_alt {
        for p in &products {
            let blanks: Vec<(i64, String)> = p
                .images
                .iter()
                .filter(|(_, alt)| alt.trim().is_empty())
                .map(|(id, _)| (*id, p.name.clone()))
                .collect();
            if blanks.is_empty() {
                continue;
            }
            if ask_first {
                ran.proposed += 1;
                db.add_review(
                    site_id,
                    "approve_alt",
                    &format!("Describe {} photo(s) on “{}”", blanks.len(), p.name),
                    Some(&p.name),
                    Some(&p.id.to_string()),
                    now,
                ).ok();
                continue;
            }
            store.set_image_alts(p.id, &blanks)?;
            ran.alts += blanks.len();
        }
        if ran.alts > 0 {
            db.log_action(site_id, "Scout",
                &format!("Added alt text to {} product image(s) that had none", ran.alts),
                None, now).ok();
        }
    }

    // ---- category descriptions, blanks only ----
    if fill_coll {
        for c in store.categories()? {
            if !c.description.trim().is_empty() {
                continue;
            }
            // A category has no body text of its own to borrow, so there is
            // nothing honest to write. It goes to the owner.
            db.add_review(
                site_id,
                "needs_words",
                &format!("The “{}” category page has no description", c.name),
                Some("Category pages rank too. A line about what's in it is enough, and it has to be yours — there's nothing on the page for us to write from."),
                Some(&format!("cat-{}", c.id)),
                now,
            ).ok();
            ran.categories += 1;
        }
    }

    // ---- do the product pages still load? ----
    if scan_links {
        for p in products.iter().take(LINKS_PER_SCAN) {
            if p.permalink.is_empty() {
                continue;
            }
            if !store.page_loads(&p.permalink) {
                ran.broken += 1;
                db.add_review(
                    site_id,
                    "broken",
                    &format!("“{}” doesn't load any more", p.name),
                    Some(&p.permalink),
                    Some(&p.id.to_string()),
                    now,
                ).ok();
            }
        }
        if ran.broken > 0 {
            db.log_action(site_id, "Scout",
                &format!("Found {} product page(s) that no longer load", ran.broken),
                None, now).ok();
        }
    }

    if ran.proposed > 0 {
        db.log_action(site_id, "Scout",
            &format!("{} change(s) waiting for you to approve", ran.proposed), None, now).ok();
    }

    Ok(ran)
}

/// Ask search engines to re-crawl the pages Scout just fixed, over
/// IndexNow. The catch: the engines only believe a key they can read at
/// the store's own root, so this works only once the owner has published
/// the one-line key file -- which the console tells them about. Until
/// then this is a quiet no-op, never an error.
fn ask_recrawl(db: &Db, site_id: i64, domain: &str, urls: &[String]) {
    if urls.is_empty() {
        return;
    }
    let key = match db.site_indexnow_key(site_id) {
        Ok(Some(k)) => k,
        Ok(None) => {
            let k = crate::oauth::generate_random_token(16);
            if db.put_site_indexnow_key(site_id, &k).is_err() {
                return;
            }
            tracing::info!(store = %domain, key = %k,
                "IndexNow key minted -- the owner publishes it as <key>.txt at the store root to turn on re-crawl asks");
            return;
        }
        Err(_) => return,
    };

    // The engines check the key file before honouring a submit. Not there
    // yet? Say nothing -- the console knows, the owner knows what to do.
    let client = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };
    let hosted = client
        .get(format!("https://{domain}/{}.txt", key))
        .send()
        .ok()
        .and_then(|r| r.text().ok())
        .map(|t| t.trim() == key)
        .unwrap_or(false);
    if !hosted {
        tracing::debug!(store = %domain, "IndexNow key file not published yet; skipping re-crawl ask");
        return;
    }

    let body = serde_json::json!({
        "host": domain,
        "key": key,
        "urlList": urls.iter().take(100).cloned().collect::<Vec<_>>(),
    });
    let sent = client
        .post("https://api.indexnow.org/indexnow")
        .json(&body)
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    if sent {
        tracing::info!(store = %domain, count = urls.len(), "re-crawl asked for Scout-fixed pages");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_that_is_not_connected_is_told_so_plainly() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        let config = crate::config::Config::test_config();
        let err = run(&db, &config, site_id, "shop.test").unwrap_err();
        let said = format!("{err}");
        assert!(said.contains("Connect your store first"), "{said}");
    }

    #[test]
    fn the_same_problem_found_twice_is_one_row() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        for _ in 0..3 {
            db.add_review(site_id, "broken", "X doesn't load", None, Some("7"), 0).unwrap();
        }
        assert_eq!(db.open_reviews(site_id).unwrap().len(), 1);
    }

    #[test]
    fn closing_a_review_needs_the_right_site() {
        let db = Db::open_in_memory().expect("db");
        let (mine, _) = db.upsert_site("mine.test", 0).expect("site");
        let (theirs, _) = db.upsert_site("theirs.test", 0).expect("site");
        db.add_review(mine, "broken", "X", None, Some("1"), 0).unwrap();
        let id = db.open_reviews(mine).unwrap()[0].0;

        assert!(!db.close_review(theirs, id, "done").unwrap(), "another site must not close it");
        assert!(db.close_review(mine, id, "done").unwrap());
        assert!(db.open_reviews(mine).unwrap().is_empty());
    }

    #[test]
    fn defaults_are_everything_on_and_nothing_gated() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        let (ask, seo, alt, coll, links) = db.scout_settings(site_id).unwrap();
        assert!(!ask, "ask-first starts off");
        assert!(seo && alt && coll && links);
    }

    #[test]
    fn a_switch_that_does_not_exist_is_refused_not_ignored() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        assert!(!db.set_scout_setting(site_id, "drop_prices", true).unwrap());
        assert!(db.set_scout_setting(site_id, "fill_alt", false).unwrap());
        let (_, _, alt, _, _) = db.scout_settings(site_id).unwrap();
        assert!(!alt);
    }
}
