//! Real-time alerts: someone is on a product page right now, and the
//! console should say so even if nobody is staring at it.
//!
//! The Live Discount is only as good as the moment it is sent in -- a code
//! offered an hour after the shopper left is a coupon nobody uses. So the
//! watch works like this: the store's own tracker already reports every
//! page view; a sweep, run whenever the console asks, notices a visitor
//! whose *latest* act was opening a product some minutes ago and has done
//! nothing since -- that is someone reading, hesitating, maybe gone. That
//! becomes an alert the console toasts, and an email for the owner who
//! isn't watching. One per visitor per page per day: a nudge, not a drip.

use std::io::Read;
use std::time::Duration;

use tiny_http::Request;

use crate::accounts;
use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::oauth::parse_query;
use crate::telemetry::{json_escape, now_millis};

const TIMEOUT: Duration = Duration::from_secs(10);
/// How idle a shopper must be before it counts as lingering. The console
/// toggle says "a few minutes"; four is the least a page read takes.
const LINGER_AFTER_MS: i64 = 4 * 60 * 1000;
/// Past this, the shopper is gone, not lingering -- alerting on a ghost
/// teaches the owner to ignore the toast.
const LINGER_UNTIL_MS: i64 = 15 * 60 * 1000;
/// No more than one email per site per half hour, whatever the traffic.
const EMAIL_COOLDOWN_MS: i64 = 30 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn body_of(request: &mut Request) -> Result<serde_json::Value, AppError> {
    use std::io::Read;
    let mut raw = String::new();
    request
        .as_reader()
        .take(2 * 1024)
        .read_to_string(&mut raw)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;
    serde_json::from_str(&raw).map_err(|_| AppError::BadRequest("That didn't come through properly.".into()))
}

/// A pretty name for a path: `/products/jacket` -> `products/jacket`. The
/// store's own addressing, minus the slashes nobody reads aloud.
fn pretty_path(path: &str) -> String {
    path.trim_matches('/').to_string()
}

/// One pass: find shoppers whose latest act is an aging product view and
/// file an alert for each that hasn't had one today. Returns how many fired.
fn sweep(db: &Db, site_id: i64, now: i64, email_to: Option<&str>, config: &Config) -> usize {
    let Ok(rows) = db.site_events_last_per_visitor(site_id) else {
        return 0;
    };
    let day = now / DAY_MS;
    let mut fired = 0;
    for (visitor, path, kind, at) in rows {
        // Two shapes of lingering, both real: the tab that went quiet (the
        // last event is an aging view), and the shopper still sitting there
        // (their "still here" heartbeats keep coming, so the last event is
        // always fresh -- what dates them is the view they've been sitting
        // on). Both point at the same question: still no cart?
        let at = match kind.as_str() {
            "view" => at,
            "here" => match db.site_event_last_view(site_id, &visitor, &path) {
                Ok(Some(vat)) => vat,
                _ => continue,
            },
            _ => continue,
        };
        let age = now - at;
        if !(LINGER_AFTER_MS..=LINGER_UNTIL_MS).contains(&age) {
            continue;
        }
        // Timestamped with the moment they landed on the page, not the
        // moment we noticed -- "5 minutes and counting" has to be true.
        let Ok(Some(alert_id)) = db.insert_site_alert(site_id, &visitor, &path, day, at) else {
            continue; // Already nudged today.
        };
        fired += 1;
        // The page's own title: "Jacket" beats "products/jacket" every time.
        let title = db
            .site_event_title(site_id, &visitor, &path)
            .ok()
            .flatten()
            .unwrap_or_else(|| pretty_path(&path));
        tracing::info!(site_id, visitor = %visitor, path = %path, "linger alert");

        // The email half: only when the owner asked for it, only when the
        // channel exists, and never twice in half an hour.
        let want_email = db.email_lingering(site_id).unwrap_or(true);
        let recently = db.emailed_alert_within(site_id, EMAIL_COOLDOWN_MS, now).unwrap_or(true);
        if !want_email || recently || email_to.is_none() || config.resend_api_key.is_empty() {
            continue;
        }
        if send_linger_email(config, email_to.unwrap(), &title, &path, (age / 60_000).max(1)) {
            let _ = db.mark_alert_emailed(alert_id);
        }
    }
    fired
}

/// Through Resend, the one email API that works with nothing but a key.
/// Failure is logged, never surfaced: a dead email channel must not make
/// the console toast fail too -- the toast is the product, email is the
/// courtesy copy.
fn send_linger_email(config: &Config, to: &str, title: &str, path: &str, minutes: i64) -> bool {
    let Ok(http) = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .build()
    else {
        return false;
    };
    let from = if config.mail_from.is_empty() {
        "GaugeData <onboarding@resend.dev>".to_string()
    } else {
        config.mail_from.clone()
    };
    let url = format!(
        "{}/app",
        config.app_url.trim_end_matches('/')
    );
    let subject = format!("Someone's on \"{}\" right now — {} min and counting", title, minutes);
    let html = format!(
        "<p>Someone has been reading <b>{}</b> <span style=\"color:#828b9f\">({})</span> in your store for about {} minutes.</p>\
         <p>A discount, right now, is the difference between a sale and a maybe. \
         <a href=\"{}\">Send one from your console</a> — it takes one click and it's a real coupon at checkout.</p>",
        html_escape(title),
        html_escape(&pretty_path(path)),
        minutes,
        html_escape(&url),
    );
    http.post("https://api.resend.com/emails")
        .bearer_auth(&config.resend_api_key)
        .json(&serde_json::json!({
            "from": from,
            "to": [to],
            "subject": subject,
            "html": html,
        }))
        .send()
        .map(|r| {
            let ok = r.status().is_success();
            if !ok {
                tracing::warn!(status = %r.status(), "linger email refused");
            }
            ok
        })
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "linger email failed");
            false
        })
}

/// The one email the account side sends: a link that lets someone who forgot
/// their password choose a new one. Same discipline as the linger copy -- a
/// dead channel is logged, never surfaced.
pub fn send_account_email(config: &Config, to: &str, subject: &str, html: &str) -> bool {
    let Ok(http) = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .build()
    else {
        return false;
    };
    let from = if config.mail_from.is_empty() {
        "GaugeData <onboarding@resend.dev>".to_string()
    } else {
        config.mail_from.clone()
    };
    http.post("https://api.resend.com/emails")
        .bearer_auth(&config.resend_api_key)
        .json(&serde_json::json!({
            "from": from,
            "to": [to],
            "subject": subject,
            "html": html,
        }))
        .send()
        .map(|r| {
            let ok = r.status().is_success();
            if !ok {
                tracing::warn!(status = %r.status(), "account email refused");
            }
            ok
        })
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "account email failed");
            false
        })
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `GET /notify?key=<site key>&after=<id>` -- the console's heartbeat.
/// Runs the sweep, then returns everything the toast hasn't seen yet.
pub fn handle_poll(request: &Request, query: &str, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    if !accounts::has_access(db, account_id, &config.owner_emails) {
        return Err(AppError::PaymentRequired("That's part of a paid plan.".into()));
    }
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let after = param(query, "after").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("that store belongs to another account".into()));
    }

    let email_to = db
        .site_account(site_id)
        .ok()
        .flatten()
        .and_then(|aid| db.email_for_account(aid).ok().flatten());
    sweep(db, site_id, now_millis(), email_to.as_deref(), config);

    let prefs = db.email_lingering(site_id).unwrap_or(true);
    let alerts = db
        .site_alerts_since(site_id, after)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let list = alerts
        .iter()
        .map(|(id, path, visitor, at)| {
            let title = db
                .site_event_title(site_id, visitor, path)
                .ok()
                .flatten()
                .unwrap_or_else(|| pretty_path(path));
            format!(
                "{{\"id\":{},\"path\":\"{}\",\"title\":\"{}\",\"at\":{},\"mins\":{}}}",
                id,
                json_escape(&pretty_path(path)),
                json_escape(&title),
                at,
                ((now_millis() - at) / 60_000).max(1)
            )
        })
        .collect::<Vec<_>>()
        .join(",");

    Ok(format!("{{\"alerts\":[{list}],\"prefs\":{{\"email\":{prefs}}}}}").into_bytes())
}

/// `POST /notify/prefs?key=<site key>` -- the settings toggle, persisted.
pub fn handle_prefs(request: &mut Request, query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let v = body_of(request)?;
    let Some((account_id, _)) = accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    let key = param(query, "key").ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("that store belongs to another account".into()));
    }
    let on = v.get("email").and_then(|x| x.as_bool()).unwrap_or(true);
    db.set_email_lingering(site_id, on)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(format!("{{\"email\":{}}} ", on).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_prettied_without_slashes() {
        assert_eq!(pretty_path("/products/jacket"), "products/jacket");
        assert_eq!(pretty_path("/"), "");
    }

    #[test]
    fn the_linger_window_leaves_ghosts_alone() {
        // Four minutes to fifteen: younger is still browsing, older is gone.
        let now = now_millis();
        assert!(!(LINGER_AFTER_MS..=LINGER_UNTIL_MS).contains(&(2 * 60 * 1000)));
        assert!((LINGER_AFTER_MS..=LINGER_UNTIL_MS).contains(&(5 * 60 * 1000)));
        assert!(!(LINGER_AFTER_MS..=LINGER_UNTIL_MS).contains(&(now - now)));
    }
}
