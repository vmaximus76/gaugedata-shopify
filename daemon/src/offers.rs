//! Live discount: a real WooCommerce coupon, and the banner that tells
//! people about it.
//!
//! Two halves, and both have to be true or the offer is a lie:
//!
//! 1. **The coupon is real.** Created through the store's own API, so it
//!    works at the till. An announcement the checkout won't honour is worse
//!    than no announcement -- the shopper finds out at the worst moment.
//! 2. **The banner comes down on time.** It is drawn from the same row that
//!    holds the expiry, so a finished offer stops being shown whether or not
//!    anybody pressed stop.
//!
//! WooCommerce coupons are always codes -- there is no automatic discount in
//! Woo the way Shopify has one -- so the code is shown on the banner rather
//! than hidden. That is a difference in the platform, not a shortcut.

use std::io::Read;

use tiny_http::Request;

use crate::accounts;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::telemetry::{json_escape, now_millis};
use crate::store::{NewCoupon, Store};

/// The longest an offer may run. Not a limit for its own sake: a banner
/// nobody remembers switching on is how a store ends up discounting for a
/// month, and the row that draws it is the row that expires it.
const MAX_DAYS: i64 = 30;

/// How many discounts one store may run at the same time.
const MAX_RUNNING: usize = 5;

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn site_of(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<(i64, String), AppError> {
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired("That's part of a paid plan.".into()));
    }
    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("That store is on another account.".into()));
    }
    Ok((site_id, domain))
}

/// What Woo calls each kind, and what an owner calls it.
pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "percent" => "% off",
        "fixed_cart" => "off the order",
        "fixed_product" => "off each item",
        _ => "off",
    }
}

/// A code someone can read down a phone line: no O/0 or I/1 confusion.
pub fn make_code(seed: u64) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut n = seed;
    let mut out = String::from("SAVE");
    for _ in 0..4 {
        out.push(ALPHABET[(n % ALPHABET.len() as u64) as usize] as char);
        n /= ALPHABET.len() as u64;
    }
    out
}

/// Amount has to be a number Woo will accept, and a discount has to discount.
pub fn check_amount(kind: &str, raw: &str) -> Result<String, AppError> {
    let value: f64 = raw
        .trim()
        .parse()
        .map_err(|_| AppError::BadRequest("The amount needs to be a number.".into()))?;
    if value <= 0.0 {
        return Err(AppError::BadRequest("The amount needs to be more than nothing.".into()));
    }
    if kind == "percent" && value > 90.0 {
        return Err(AppError::BadRequest(
            "That's over 90% off. If you meant it, set it in your store directly.".into(),
        ));
    }
    Ok(format!("{value}"))
}

// ----------------------------------------------------------------- reading

/// `GET /offer?key=` -- what the console shows.
pub fn handle_get(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let connected = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .is_some();

    // All of them. A store can announce a category sale and a single-product
    // one at the same time; they are two different messages to two different
    // sets of shoppers, and making them take turns meant stopping one to
    // start the other.
    let running = db
        .running_offers(site_id, now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let offers = running
        .iter()
        .map(|(id, _, code, headline, kind, amount, scope, ends_at, _)| {
            format!(
                "{{\"id\":{},\"code\":\"{}\",\"headline\":\"{}\",\"kind\":\"{}\",\"amount\":\"{}\",\"scope\":\"{}\",\"endsAt\":{}}}",
                id,
                json_escape(code),
                json_escape(headline),
                json_escape(kind),
                json_escape(amount),
                json_escape(scope),
                ends_at
            )
        })
        .collect::<Vec<_>>()
        .join(",");

    Ok(format!("{{\"connected\":{connected},\"offers\":[{offers}]}}").into_bytes())
}

/// `GET /offer/live?key=` -- what the pasted line asks for, on every page.
///
/// Public, like the rest of what the line reads: it carries only what the
/// banner says, which is what every shopper is meant to see anyway.
pub fn handle_live(query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let now = now_millis();
    let running = db
        .running_offers(site_id, now)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Every one of them, with what each covers. The page decides which
    // belongs where it is standing -- only the browser knows that.
    let list = running
        .iter()
        .map(|(_, _, code, headline, kind, amount, _, ends_at, paths)| {
            format!(
                "{{\"headline\":\"{}\",\"code\":\"{}\",\"kind\":\"{}\",\"amount\":\"{}\",\"endsAt\":{},\"paths\":[{}]}}",
                json_escape(headline),
                json_escape(code),
                json_escape(kind),
                json_escape(amount),
                ends_at,
                paths
                    .split('\n')
                    .filter(|p| !p.trim().is_empty())
                    .map(|p| format!("\"{}\"", json_escape(p)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect::<Vec<_>>()
        .join(",");

    Ok(format!("{{\"on\":{},\"offers\":[{list}]}}", !running.is_empty()).into_bytes())
}

/// `GET /offer/targets?key=` -- what the category and product pickers list.
///
/// Read from the store itself, so it is their real catalogue and not a
/// guess. Empty until the store is connected, which is the honest answer:
/// we have nothing to list until then.
pub fn handle_targets(
    request: &Request,
    query: &str,
    db: &Db,
    config: &Config,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, domain) = site_of(request, query, db, owner_emails)?;
    crate::platform_connect::ensure_fresh_shopify(db, config, site_id)?;

    let Some((platform, a, b, _, _)) = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Ok(b"{\"connected\":false,\"categories\":[],\"products\":[]}".to_vec());
    };

    let store = Store::open(&platform, &domain, &a, &b)?;
    let cats: Vec<String> = store
        .categories()?
        .iter()
        .map(|c| format!("{{\"id\":{},\"name\":\"{}\"}}", c.id, json_escape(&c.name)))
        .collect();
    let prods: Vec<String> = store
        .products()?
        .iter()
        .map(|p| format!("{{\"id\":{},\"name\":\"{}\"}}", p.id, json_escape(&p.name)))
        .collect();

    Ok(format!(
        "{{\"connected\":true,\"categories\":[{}],\"products\":[{}]}}",
        cats.join(","),
        prods.join(",")
    )
    .into_bytes())
}

/// Just the path of a product URL, which is all the tracker compares.
pub fn path_of(url: &str) -> String {
    let after = url.split("://").nth(1).unwrap_or(url);
    match after.find('/') {
        Some(i) => after[i..].split(['?', '#']).next().unwrap_or("/").trim_end_matches('/').to_string(),
        None => String::new(),
    }
}

// ----------------------------------------------------------------- writing

fn body_of(request: &mut Request) -> Result<serde_json::Value, AppError> {
    let mut raw = String::new();
    request
        .as_reader()
        .take(8 * 1024)
        .read_to_string(&mut raw)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;
    serde_json::from_str(&raw)
        .map_err(|_| AppError::BadRequest("That didn't come through properly.".into()))
}

/// `POST /offer?key=` -- make it real, then show it.
///
/// The coupon is created first. If the store refuses, nothing is stored and
/// no banner appears -- so there is never a banner without a coupon behind
/// it.
pub fn handle_create(
    request: &mut Request,
    query: &str,
    db: &Db,
    config: &Config,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, domain) = site_of(request, query, db, owner_emails)?;
    crate::platform_connect::ensure_fresh_shopify(db, config, site_id)?;

    let Some((platform, a, b, _, _)) = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::BadRequest(
            "Connect your store first, or the code won't work at checkout.".into(),
        ));
    };

    let body = body_of(request)?;
    let headline = body.get("headline").and_then(|x| x.as_str()).unwrap_or("").trim();
    let kind = body.get("kind").and_then(|x| x.as_str()).unwrap_or("percent");
    let amount_raw = body.get("amount").and_then(|x| x.as_str()).unwrap_or("");
    let days = body.get("days").and_then(|x| x.as_i64()).unwrap_or(7);
    let scope = body.get("scope").and_then(|x| x.as_str()).unwrap_or("all");
    let minimum = body.get("minimum").and_then(|x| x.as_str()).unwrap_or("").trim();
    let free_shipping = body.get("free_shipping").and_then(|x| x.as_bool()).unwrap_or(false);
    let once_per_customer = body.get("once_per_customer").and_then(|x| x.as_bool()).unwrap_or(true);
    let exclude_sale = body.get("exclude_sale").and_then(|x| x.as_bool()).unwrap_or(true);

    if headline.is_empty() {
        return Err(AppError::BadRequest("Give it a line for the banner.".into()));
    }
    if !matches!(kind, "percent" | "fixed_cart" | "fixed_product") {
        return Err(AppError::BadRequest("That isn't a kind of discount we know.".into()));
    }
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(AppError::BadRequest(
            format!("Pick something between a day and {MAX_DAYS} days.").into(),
        ));
    }
    let amount = check_amount(kind, amount_raw)?;

    // Several may run at once, but not without end: a store that has lost
    // count of its own discounts is a store discounting by accident.
    let now = now_millis();
    let already = db
        .running_offers(site_id, now)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    if already.len() >= MAX_RUNNING {
        return Err(AppError::BadRequest(
            format!("You already have {MAX_RUNNING} discounts running. Stop one before starting another.").into(),
        ));
    }

    let code = body
        .get("code")
        .and_then(|x| x.as_str())
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| make_code(now as u64));

    // Two live banners quoting the same code is one code doing two jobs;
    // stopping either would delete it out from under the other.
    if already.iter().any(|o| o.2.eq_ignore_ascii_case(&code)) {
        return Err(AppError::BadRequest(
            format!("The code {code} is already running. Pick another.").into(),
        ));
    }

    let ends_at = now + days * 24 * 60 * 60 * 1000;
    let expires = iso_day(ends_at);

    let target = body.get("target").and_then(|x| x.as_i64());
    if matches!(scope, "product" | "category") && target.is_none() {
        return Err(AppError::BadRequest(
            "Pick which one it applies to.".into(),
        ));
    }

    let store = Store::open(&platform, &domain, &a, &b)?;
    if !store.can_write() {
        return Err(AppError::BadRequest(format!(
            "{platform} only lets us read, so we can't create a code there."
        )));
    }

    // Which pages the bar may show on, resolved now and stored -- the tracker
    // must never have to ask the store anything.
    let mut paths: Vec<String> = Vec::new();
    let mut product_ids = None;
    let mut category_ids = None;

    match (scope, target) {
        ("product", Some(id)) => {
            product_ids = Some(vec![id]);
            if let Some(p) = store.products()?.into_iter().find(|p| p.id == id) {
                let path = path_of(&p.permalink);
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }
        ("category", Some(id)) => {
            category_ids = Some(vec![id]);
            // Every product in it, so the bar knows where it belongs.
            for p in store.products()? {
                let path = path_of(&p.permalink);
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }
        _ => {}
    }

    if matches!(scope, "product" | "category") && paths.is_empty() {
        return Err(AppError::BadRequest(
            "We couldn't find any pages for that, so nobody would see the bar.".into(),
        ));
    }

    let coupon_id = Some(store.create_coupon(&NewCoupon {
        code: code.clone(),
        headline: headline.to_string(),
        kind: kind.to_string(),
        amount: amount.clone(),
        expires: iso_day(ends_at),
        minimum: minimum.to_string(),
        free_shipping,
        once_per_customer,
        exclude_sale,
        product_ids,
        category_ids,
    })?);

    db.start_offer(site_id, coupon_id, &code, headline, kind, &amount, scope, &paths.join("\n"), now, ends_at)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    db.log_action(
        site_id,
        "You",
        &format!("Started a discount: {amount}{} , code {code}", kind_label(kind)),
        Some(headline),
        now,
    )
    .ok();

    Ok(format!("{{\"code\":\"{}\",\"endsAt\":{}}}", json_escape(&code), ends_at).into_bytes())
}

/// `POST /offer/stop?key=` -- take the banner down and kill the code.
pub fn handle_stop(
    request: &mut Request,
    query: &str,
    db: &Db,
    config: &Config,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, domain) = site_of(request, query, db, owner_emails)?;
    crate::platform_connect::ensure_fresh_shopify(db, config, site_id)?;
    let now = now_millis();

    // Which one. Several may be running, so "stop" has to name its target;
    // with nothing named we stop the newest, which is what a single-offer
    // store means by it anyway.
    let mut raw = String::new();
    request.as_reader().take(1024).read_to_string(&mut raw).ok();
    let wanted = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("id").and_then(|x| x.as_i64()));

    let found = match wanted {
        Some(want) => db.running_offer_by_id(site_id, want, now),
        None => db.running_offer(site_id, now),
    }
    .map_err(|e| AppError::Internal(e.to_string()))?;

    let Some((id, coupon_id, code, _, _, _, _, _, _)) = found else {
        return Err(AppError::BadRequest("That discount isn't running.".into()));
    };

    // The banner comes down either way. A code that outlives its banner is
    // the lesser of the two problems, and the owner is told if it happens.
    db.stop_offer(site_id, id, now)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut warning = String::new();
    if let (Some(cid), Ok(Some((platform, a, b, _, _)))) = (coupon_id, db.site_connection(site_id)) {
        if let Ok(store) = Store::open(&platform, &domain, &a, &b) {
            if store.delete_coupon(cid).is_err() {
                warning = format!("The banner is down, but the code {code} may still work at checkout \u{2014} delete it in your store's discounts list.");
                tracing::warn!(store = %domain, code = %code, "coupon could not be deleted");
            }
        }
    }

    db.log_action(site_id, "You", &format!("Stopped the discount ({code})"), None, now).ok();
    Ok(format!("{{\"stopped\":true,\"warning\":\"{}\"}}", json_escape(&warning)).into_bytes())
}

/// `YYYY-MM-DDTHH:MM:SS`, which is what Woo wants. Computed without pulling
/// in a date library for one format string.
pub fn iso_day(ms: i64) -> String {
    let secs = ms / 1000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (mut y, mut d) = (1970i64, days);
    loop {
        let len = if leap(y) { 366 } else { 365 };
        if d < len {
            break;
        }
        d -= len;
        y += 1;
    }
    let months = [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 0;
    while d >= months[m] {
        d -= months[m];
        m += 1;
    }
    format!(
        "{y:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        m + 1,
        d + 1,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_avoids_letters_people_mishear() {
        for seed in [0u64, 7, 12345, u64::MAX] {
            let c = make_code(seed);
            assert!(c.starts_with("SAVE"));
            assert_eq!(c.len(), 8);
            for ch in c.chars() {
                assert!(!"O0I1".contains(ch), "{c} has a character people confuse");
            }
        }
    }

    #[test]
    fn an_amount_has_to_be_a_number_and_has_to_discount() {
        assert!(check_amount("percent", "abc").is_err());
        assert!(check_amount("percent", "0").is_err());
        assert!(check_amount("percent", "-5").is_err());
        assert_eq!(check_amount("percent", "20").unwrap(), "20");
        assert_eq!(check_amount("fixed_cart", "7.5").unwrap(), "7.5");
    }

    #[test]
    fn a_percentage_that_is_almost_free_is_refused() {
        // 95% off is nearly always a typo for 9.5% or 59%.
        assert!(check_amount("percent", "95").is_err());
        assert!(check_amount("percent", "90").is_ok());
        // Not a percentage, so no ceiling -- $95 off a sofa is ordinary.
        assert!(check_amount("fixed_cart", "95").is_ok());
    }

    #[test]
    fn the_expiry_is_the_format_woo_asks_for() {
        assert_eq!(iso_day(0), "1970-01-01T00:00:00");
        assert_eq!(iso_day(86_400_000), "1970-01-02T00:00:00");
        // A leap day, which the naive version of this gets wrong.
        assert_eq!(iso_day(951_782_400_000), "2000-02-29T00:00:00");
        assert_eq!(iso_day(1_789_167_342_688), "2026-09-11T22:55:42");
    }

    #[test]
    fn only_the_path_matters_for_matching() {
        assert_eq!(path_of("https://shop.test/product/tallboy/"), "/product/tallboy");
        assert_eq!(path_of("https://shop.test/product/tallboy?ref=x"), "/product/tallboy");
        assert_eq!(path_of("https://shop.test/a/b#frag"), "/a/b");
        assert_eq!(path_of("https://shop.test"), "");
    }

    #[test]
    fn several_discounts_can_run_at_once_and_stop_one_at_a_time() {
        // A category sale and a single-product sale are two announcements to
        // two sets of shoppers. Making them take turns meant stopping one to
        // start the other.
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        let a = db
            .start_offer(site_id, None, "SAVE10", "Ten off", "percent", "10", "all", "", 0, 9_999)
            .unwrap();
        let b = db
            .start_offer(site_id, None, "SAVE20", "Twenty off", "percent", "20", "category", "", 1, 9_999)
            .unwrap();

        let running = db.running_offers(site_id, 500).unwrap();
        assert_eq!(running.len(), 2, "both are live");
        assert_eq!(running[0].0, b, "newest first");

        // Stopping names its target rather than meaning "the newest".
        assert!(db.stop_offer(site_id, a, 600).unwrap());
        let left = db.running_offers(site_id, 700).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].2, "SAVE20", "the one nobody stopped is untouched");

        // And it can still be found by id, which is how stop reaches it.
        assert!(db.running_offer_by_id(site_id, b, 700).unwrap().is_some());
        assert!(db.running_offer_by_id(site_id, a, 700).unwrap().is_none(), "already stopped");
    }

    #[test]
    fn an_expired_offer_is_not_running() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("shop.test", 0).expect("site");
        db.start_offer(site_id, Some(1), "SAVE20", "20% off", "percent", "20", "all", "", 0, 1_000)
            .unwrap();
        assert!(db.running_offer(site_id, 500).unwrap().is_some(), "still inside its window");
        assert!(db.running_offer(site_id, 2_000).unwrap().is_none(), "past its end");
    }

    #[test]
    fn stopping_needs_the_right_site() {
        let db = Db::open_in_memory().expect("db");
        let (mine, _) = db.upsert_site("mine.test", 0).unwrap();
        let (theirs, _) = db.upsert_site("theirs.test", 0).unwrap();
        let id = db.start_offer(mine, None, "X", "h", "percent", "10", "all", "", 0, 9_999).unwrap();
        assert!(!db.stop_offer(theirs, id, 1).unwrap());
        assert!(db.stop_offer(mine, id, 1).unwrap());
        assert!(db.running_offer(mine, 2).unwrap().is_none());
    }
}
