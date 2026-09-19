//! What the Live Scout page reads and writes.
//!
//! One GET for the whole page and three small POSTs, all scoped to a site the
//! signed-in account actually holds. Nothing here trusts a site key on its
//! own: the key is public by design, so it says which store, never who may
//! act on it.

use std::io::Read;

use tiny_http::Request;

use crate::accounts;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::store::Store;
use crate::telemetry::{json_escape, now_millis};

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

/// The store this request is about, once we're satisfied it's theirs to touch.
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

/// `GET /scout?key=` -- the whole page: what needs you, what's switched on,
/// and what Scout has done.
/// `GET /products?key=` -- the product details page.
///
/// Every product the store has, and the two things about each one that
/// decide whether search engines can make anything of it: whether it has a
/// description of its own, and whether its pictures are described.
///
/// Read live from the store rather than from anything we cached. A page
/// telling an owner a description is missing, when they wrote it an hour
/// ago, teaches them not to trust the page.
pub fn handle_products(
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
        // Not an error: it is the ordinary state of a store that hasn't
        // connected yet, and the page says so in its own words.
        return Ok(b"{\"connected\":false,\"products\":[]}".to_vec());
    };

    let store = Store::open(&platform, &domain, &a, &b)?;
    let products = store.products()?;

    let items: Vec<String> = products
        .iter()
        .map(|p| {
            let no_alt = p.images.iter().filter(|(_, alt)| alt.trim().is_empty()).count();
            format!(
                "{{\"id\":{},\"name\":\"{}\",\"url\":\"{}\",\"described\":{},\"images\":{},\"missingAlt\":{}}}",
                p.id,
                json_escape(&p.name),
                json_escape(&p.permalink),
                !p.short_description.trim().is_empty(),
                p.images.len(),
                no_alt
            )
        })
        .collect();

    Ok(format!(
        "{{\"connected\":true,\"platform\":\"{}\",\"products\":[{}]}}",
        json_escape(&platform),
        items.join(",")
    )
    .into_bytes())
}

/// `GET /actions?key=` -- the log strip at the foot of the live page.
///
/// The same rows Scout's page shows, on their own, so a page that has
/// nothing to do with Scout can carry them without pulling in findings and
/// settings it will never draw.
pub fn handle_actions(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let log: Vec<String> = db
        .recent_actions(site_id, 20)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .iter()
        .map(|(actor, summary, _, at)| {
            format!(
                "{{\"actor\":\"{}\",\"summary\":\"{}\",\"at\":{}}}",
                json_escape(actor),
                json_escape(summary),
                at
            )
        })
        .collect();
    Ok(format!("{{\"log\":[{}]}}", log.join(",")).into_bytes())
}

pub fn handle_get(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;

    let (ask_first, fill_seo, fill_alt, fill_coll, scan_links) = db
        .scout_settings(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let reviews: Vec<String> = db
        .open_reviews(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .iter()
        .map(|(id, kind, headline, detail, _, found_at)| {
            format!(
                "{{\"id\":{},\"kind\":\"{}\",\"headline\":\"{}\",\"detail\":\"{}\",\"at\":{}}}",
                id,
                json_escape(kind),
                json_escape(headline),
                json_escape(detail.as_deref().unwrap_or("")),
                found_at
            )
        })
        .collect();

    let log: Vec<String> = db
        .recent_actions(site_id, 25)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .iter()
        .map(|(actor, summary, _, at)| {
            format!(
                "{{\"actor\":\"{}\",\"summary\":\"{}\",\"at\":{}}}",
                json_escape(actor),
                json_escape(summary),
                at
            )
        })
        .collect();

    let connected = db
        .site_connection(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .is_some();

    Ok(format!(
        "{{\"connected\":{},\"settings\":{{\"ask_first\":{},\"fill_seo\":{},\"fill_alt\":{},\"fill_coll\":{},\"scan_links\":{}}},\"review\":[{}],\"log\":[{}]}}",
        connected,
        ask_first, fill_seo, fill_alt, fill_coll, scan_links,
        reviews.join(","),
        log.join(",")
    )
    .into_bytes())
}

/// `GET /dismissed?key=` and `POST /dismissed?key=` -- findings the owner
/// has put away.
///
/// Not everything worth mentioning is worth doing. A store with no reviews
/// does not need telling about reviews on every visit, and a list that
/// cannot be cleared stops being a list of things to do.
pub fn handle_dismissed_get(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let ids: Vec<String> = db
        .dismissed(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .iter()
        .map(|f| format!("\"{}\"", json_escape(f)))
        .collect();
    Ok(format!("{{\"dismissed\":[{}]}}", ids.join(",")).into_bytes())
}

pub fn handle_dismissed_set(
    request: &mut Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let body = body_of(request)?;
    let finding = body.get("finding").and_then(|x| x.as_str()).unwrap_or("");
    let away = body.get("away").and_then(|x| x.as_bool()).unwrap_or(true);
    if finding.is_empty() {
        return Err(AppError::BadRequest("which finding?".into()));
    }
    db.set_dismissed(site_id, finding, away, now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(b"{\"ok\":true}".to_vec())
}

fn body_of(request: &mut Request) -> Result<serde_json::Value, AppError> {
    let mut raw = String::new();
    request
        .as_reader()
        .take(8 * 1024)
        .read_to_string(&mut raw)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;
    serde_json::from_str(&raw).map_err(|_| AppError::BadRequest("That didn't come through properly.".into()))
}

/// `POST /scout/setting?key=` -- flip one switch, and mean it.
pub fn handle_setting(
    request: &mut Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let body = body_of(request)?;
    let name = body.get("name").and_then(|x| x.as_str()).unwrap_or("");
    let on = body.get("on").and_then(|x| x.as_bool()).unwrap_or(false);

    if !db
        .set_scout_setting(site_id, name, on)
        .map_err(|e| AppError::Internal(e.to_string()))?
    {
        return Err(AppError::BadRequest("There's no such setting.".into()));
    }
    db.log_action(
        site_id,
        "You",
        &format!("Turned {} {}", pretty(name), if on { "on" } else { "off" }),
        None,
        now_millis(),
    )
    .ok();
    Ok(b"{\"ok\":true}".to_vec())
}

fn pretty(name: &str) -> &str {
    match name {
        "ask_first" => "\u{201c}ask me first\u{201d}",
        "fill_seo" => "filling in missing product descriptions",
        "fill_alt" => "adding missing image alt text",
        "fill_coll" => "filling in missing category descriptions",
        "scan_links" => "the broken link scan",
        other => other,
    }
}

/// `POST /scout/run?key=` -- do it now rather than waiting for the sweep.
pub fn handle_run(
    request: &Request,
    query: &str,
    db: &Db,
    config: &Config,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, domain) = site_of(request, query, db, owner_emails)?;
    crate::platform_connect::ensure_fresh_shopify(db, config, site_id)?;
    let ran = crate::scout_site::run(db, config, site_id, &domain)?;
    Ok(format!(
        "{{\"descriptions\":{},\"alts\":{},\"categories\":{},\"broken\":{},\"proposed\":{}}}",
        ran.descriptions, ran.alts, ran.categories, ran.broken, ran.proposed
    )
    .into_bytes())
}

/// `POST /scout/review?key=` -- deal with one item on the review list.
pub fn handle_review(
    request: &mut Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let (site_id, _) = site_of(request, query, db, owner_emails)?;
    let body = body_of(request)?;
    let id = body.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
    let decision = body.get("decision").and_then(|x| x.as_str()).unwrap_or("");

    let state = match decision {
        "done" => "done",
        "skip" => "skipped",
        _ => return Err(AppError::BadRequest("That isn't a decision we know.".into())),
    };

    if !db
        .close_review(site_id, id, state)
        .map_err(|e| AppError::Internal(e.to_string()))?
    {
        return Err(AppError::NotFound);
    }
    Ok(b"{\"ok\":true}".to_vec())
}
