//! Pay first, then make an account.
//!
//! The front door is a button on the marketing site, not a sign-up form. It
//! sends someone straight to Stripe with no account at all; they pay; and
//! only then do they land on a page to choose a password. There is no way to
//! reach the console without having paid, which is the whole point -- an
//! account nobody paid for is an account that sits there forever costing us
//! the visitor traffic it reports.
//!
//! Two rules, and both are about not trusting the browser:
//!
//! 1. **The returning URL proves nothing on its own.** Anyone can type a
//!    `session_id`. Every one is fetched back from Stripe and checked before
//!    it is allowed to create anything.
//! 2. **A paid session makes exactly one account.** Once claimed, the same
//!    session cannot make another -- otherwise one payment is an unlimited
//!    supply of logins.

use std::io::Read;
use std::time::Duration;

use tiny_http::{Header, Request, Response};

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;

type Reply = Response<std::io::Cursor<Vec<u8>>>;

const TIMEOUT: Duration = Duration::from_secs(20);

/// Which plan a link asks for. Anything unrecognised is the single-store one
/// rather than an error -- a mistyped marketing link should still sell.
fn price_for<'a>(plan: &str, config: &'a Config) -> (&'a str, i64) {
    match plan {
        "many" | "multi" | "stores" => (config.stripe_price_many.as_str(), crate::billing_stripe::MANY_SITES),
        "agency" => (config.stripe_price_agency.as_str(), crate::billing_stripe::AGENCY_SITES),
        _ => (config.stripe_price_id.as_str(), 1),
    }
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn client() -> Result<reqwest::blocking::Client, AppError> {
    reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))
}

// ------------------------------------------------------------- subscribe

/// `GET /subscribe?plan=one|many|agency` -- what the buttons on the website point at.
///
/// No account, no session, nothing to sign in to. Returns the Stripe address
/// to send them to.
pub fn handle_subscribe(query: &str, config: &Config) -> Result<String, AppError> {
    let plan = param(query, "plan").unwrap_or("one");
    let (price, _) = price_for(plan, config);

    if config.stripe_secret.is_empty() || price.is_empty() {
        return Err(AppError::Internal(
            "Payments aren't switched on yet. Nothing has been charged.".into(),
        ));
    }

    let base = config.app_url.trim_end_matches('/');
    let form = [
        ("mode", "subscription".to_string()),
        ("line_items[0][price]", price.to_string()),
        ("line_items[0][quantity]", "1".to_string()),
        // Asked for explicitly. Checkout does not inherit the trial from the
        // price, and a page that says "3 days free" while the card is charged
        // on day one is a promise broken at the worst possible moment.
        (
            "subscription_data[trial_period_days]",
            config.trial_days.to_string(),
        ),
        // Stripe collects the email. We never ask for it twice.
        ("success_url", format!("{base}/welcome?s={{CHECKOUT_SESSION_ID}}")),
        ("cancel_url", config.marketing_url.clone()),
    ];

    let body = client()?
        .post("https://api.stripe.com/v1/checkout/sessions")
        .basic_auth(&config.stripe_secret, Some(""))
        .form(&form)
        .send()
        .and_then(|r| r.text())
        .map_err(|_| AppError::Internal("We couldn't reach the payment page. Try again shortly.".into()))?;

    let parsed: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| AppError::Internal("The payment page didn't come back as expected.".into()))?;

    parsed["url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| {
            let why = parsed["error"]["message"]
                .as_str()
                .unwrap_or("the payment page didn't come back as expected");
            tracing::warn!(stripe_error = %why, "stripe: checkout session refused");
            AppError::Internal(format!("Stripe couldn't start a checkout: {why}"))
        })
}

// --------------------------------------------------------------- welcome

/// What Stripe says about a finished checkout. Only ever built from a fetch
/// against Stripe's own API, never from anything in the URL.
pub struct Paid {
    pub email: String,
    pub customer: Option<String>,
    pub price: Option<String>,
}

/// Fetch the session back and decide whether it actually paid for anything.
///
/// `payment_status` is the field that matters. A session can exist, and be
/// "complete", without money having moved -- and a trial subscription reads
/// as `no_payment_required`, which is paid as far as access goes.
fn look_up(session_id: &str, config: &Config) -> Result<Paid, AppError> {
    if config.stripe_secret.is_empty() {
        return Err(AppError::Internal("Payments aren't switched on yet.".into()));
    }
    let url = format!(
        "https://api.stripe.com/v1/checkout/sessions/{}?expand[]=line_items",
        session_id
    );
    let body = client()?
        .get(&url)
        .basic_auth(&config.stripe_secret, Some(""))
        .send()
        .and_then(|r| r.text())
        .map_err(|_| AppError::Internal("We couldn't check that payment. Try again shortly.".into()))?;

    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| AppError::Internal("That payment didn't come back as expected.".into()))?;

    let status = v.get("payment_status").and_then(|x| x.as_str()).unwrap_or("");
    if status != "paid" && status != "no_payment_required" {
        return Err(AppError::Unauthorized(
            "That payment hasn't gone through, so there's nothing to set up yet.".into(),
        ));
    }

    // Stripe collected this at checkout; it is the address they typed.
    let email = v
        .get("customer_details")
        .and_then(|d| d.get("email"))
        .and_then(|x| x.as_str())
        .or_else(|| v.get("customer_email").and_then(|x| x.as_str()))
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if email.is_empty() {
        return Err(AppError::Internal(
            "That payment came back without an email address, so we can't set the account up.".into(),
        ));
    }

    Ok(Paid {
        email,
        customer: v.get("customer").and_then(|x| x.as_str()).map(str::to_string),
        price: v
            .get("line_items")
            .and_then(|l| l.get("data"))
            .and_then(|d| d.as_array())
            .and_then(|a| a.first())
            .and_then(|i| i.get("price"))
            .and_then(|p| p.get("id"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
    })
}

fn json_reply(body: String) -> Reply {
    let mut r = Response::from_data(body.into_bytes());
    r.add_header(
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap(),
    );
    r
}

/// `GET /welcome/info?s=<checkout session>` -- who just paid, so the sign-in
/// page can fill the address in and ask only for a password.
///
/// Says nothing a person couldn't already see on their own Stripe receipt,
/// and only ever for a session that actually paid.
pub fn handle_info(query: &str, db: &Db, config: &Config) -> Result<Reply, AppError> {
    let session = param(query, "s").unwrap_or("");
    if session.is_empty() {
        return Err(AppError::BadRequest("There's no payment to set up here.".into()));
    }
    let paid = look_up(session, config)?;

    // Paying twice with the same address shouldn't strand anyone: say so and
    // let the page offer a sign-in instead of a dead end.
    let existing = db.account_by_email(&paid.email).ok().flatten().is_some();

    Ok(json_reply(format!(
        "{{\"email\":\"{}\",\"existing\":{}}}",
        crate::telemetry::json_escape(&paid.email),
        existing
    )))
}

/// `POST /welcome` -- set the password, get the account.
pub fn handle_claim(request: &mut Request, db: &Db, config: &Config, secure: bool) -> Result<Reply, AppError> {
    let mut body = String::new();
    request
        .as_reader()
        .take(8 * 1024)
        .read_to_string(&mut body)
        .map_err(|_| AppError::BadRequest("unreadable body".into()))?;

    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| AppError::BadRequest("That didn't come through properly.".into()))?;
    let session = v.get("s").and_then(|x| x.as_str()).unwrap_or("");
    let password = v.get("password").and_then(|x| x.as_str()).unwrap_or("");

    if password.chars().count() < 8 {
        return Err(AppError::BadRequest("Please use at least 8 characters.".into()));
    }

    // Checked against Stripe again, on the way in. The form could have been
    // posted by anything.
    let paid = look_up(session, config)?;

    let hash = crate::accounts::hash_password(password)?;
    let now = crate::telemetry::now_millis();

    // One paid session, one account. A second attempt finds the address
    // taken and stops here rather than minting another login.
    let account_id = db
        .create_account(&paid.email, &hash, now)
        .map_err(|_| AppError::BadRequest(
            "There's already an account with that address. Sign in with your existing password.".into(),
        ))?;

    // Access starts now. The webhook remains the only thing that can change
    // this later -- it is what handles renewals, failures and cancellation.
    let allowed = paid
        .price
        .as_deref()
        .filter(|p| !config.stripe_price_many.is_empty() && *p == config.stripe_price_many)
        .map(|_| crate::billing_stripe::MANY_SITES)
        .unwrap_or(1);

    db.set_subscription(account_id, paid.customer.as_deref(), "active", None, Some(allowed), now)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let token = crate::accounts::new_session_for(db, account_id, now)?;
    let mut reply = Response::from_data(
        format!("{{\"email\":\"{}\"}}", crate::telemetry::json_escape(&paid.email)).into_bytes(),
    );
    reply.add_header(
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap(),
    );
    reply.add_header(crate::accounts::session_cookie_for(&token, secure));
    tracing::info!(account_id, allowed, "paid signup completed");
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = crate::config::Config::load();
        c.stripe_price_id = "price_one".into();
        c.stripe_price_many = "price_many".into();
        c
    }

    #[test]
    fn a_mistyped_plan_still_sells_the_single_store_one() {
        let c = cfg();
        assert_eq!(price_for("one", &c).0, "price_one");
        assert_eq!(price_for("nonsense", &c).0, "price_one");
        assert_eq!(price_for("", &c).0, "price_one");
    }

    #[test]
    fn the_larger_plan_is_asked_for_by_name() {
        let c = cfg();
        assert_eq!(price_for("many", &c), ("price_many", crate::billing_stripe::MANY_SITES));
        assert_eq!(price_for("multi", &c), ("price_many", crate::billing_stripe::MANY_SITES));
    }

}
