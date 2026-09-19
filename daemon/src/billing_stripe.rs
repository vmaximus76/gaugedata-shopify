//! Taking money, for the standalone SKU.
//!
//! The card never touches this daemon. Checkout happens on Stripe's own page,
//! so we never see, store or transmit a card number, and our exposure is the
//! smallest it can be.
//!
//! Two rules carried over from the Shopify side, because they are the two
//! that quietly break real billing:
//!
//! 1. **Status is only ever written from a verified webhook.** The browser
//!    coming back from checkout proves nothing -- anyone can visit that URL.
//! 2. **Webhooks are verified and idempotent.** Stripe retries, so the same
//!    event will arrive more than once, and an unverified endpoint is a way
//!    for anyone to mark themselves as paid.

use std::io::Read;

use hmac::{Hmac, Mac};
use sha2::Sha256;
use tiny_http::Request;

use crate::config::Config;
use crate::db::Db;

/// Each plan's store allowance. Numbers rather than "unlimited" because
/// the console has to say something, and nobody runs 50 storefronts off
/// one login by accident.
pub const MANY_SITES: i64 = 5;
pub const AGENCY_SITES: i64 = 25;
use crate::errors::AppError;

type HmacSha256 = Hmac<Sha256>;

/// Stripe signs the raw body with a timestamp. Both halves matter: without the
/// timestamp check a captured request could be replayed forever.
const MAX_AGE_SECONDS: i64 = 5 * 60;

pub fn verify_signature(raw_body: &[u8], header: &str, secret: &str, now_secs: i64) -> bool {
    if secret.is_empty() {
        return false;
    }

    let mut timestamp: Option<i64> = None;
    let mut signatures: Vec<&str> = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => timestamp = v.parse().ok(),
            Some(("v1", v)) => signatures.push(v),
            _ => {}
        }
    }

    let Some(t) = timestamp else { return false };
    if (now_secs - t).abs() > MAX_AGE_SECONDS {
        return false;
    }

    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    let expected = hex::encode(mac.finalize().into_bytes());

    // Constant-time across every candidate: Stripe sends more than one during
    // a secret rotation.
    signatures
        .iter()
        .any(|given| constant_time_eq(given.as_bytes(), expected.as_bytes()))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Stripe's event payload is nested, and several objects inside it carry
/// their own `type`, `status` and `customer` fields.
///
/// This was originally read with a naive string search for `"type":`, which
/// found `automatic_tax.liability.type` -- a field whose value is "stripe" --
/// long before the event's own type at the top level. Every webhook was
/// therefore classified as an unknown kind, answered 200, and wrote nothing.
/// Parse it, don't scan it.
struct Event {
    kind: String,
    customer: Option<String>,
    reference: Option<i64>,
    status: Option<String>,
    period_end: Option<i64>,
    /// The price they are on, which is what says how many stores they get.
    price: Option<String>,
}

/// Which price this event is about. Checkout puts it on the line items we
/// don't get here, so the subscription's own item is the reliable place;
/// a checkout session carries it under `plan` or not at all.
fn price_of(object: &serde_json::Value) -> Option<String> {
    object
        .get("items")
        .and_then(|i| i.get("data"))
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|item| item.get("price"))
        .and_then(|p| p.get("id"))
        .and_then(|x| x.as_str())
        .or_else(|| object.get("plan").and_then(|p| p.get("id")).and_then(|x| x.as_str()))
        .map(str::to_string)
}

fn parse_event(body: &str) -> Option<Event> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    // The event's own type, at the top level -- never one from inside it.
    let kind = v.get("type")?.as_str()?.to_string();
    let object = v.get("data").and_then(|d| d.get("object"));

    let field = |name: &str| -> Option<String> {
        object
            .and_then(|o| o.get(name))
            .and_then(|x| x.as_str())
            .map(str::to_string)
    };

    Some(Event {
        kind,
        customer: field("customer"),
        // Checkout carries it directly; a subscription event carries it in
        // metadata, because Stripe only offers client_reference_id at checkout.
        reference: field("client_reference_id")
            .or_else(|| {
                object
                    .and_then(|o| o.get("metadata"))
                    .and_then(|m| m.get("account_id"))
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
            })
            .and_then(|v| v.parse().ok()),
        status: field("status"),
        price: object.and_then(price_of),
        period_end: object
            .and_then(|o| o.get("current_period_end").or_else(|| o.get("period_end")))
            .and_then(|x| x.as_i64()),
    })
}

/// `POST /billing/checkout` — start paying. Returns where to send them.
pub fn handle_checkout(
    request: &Request,
    db: &Db,
    config: &Config,
) -> Result<Vec<u8>, AppError> {
    let Some((account_id, email)) = crate::accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("Please sign in first.".into()));
    };

    // Never send someone to a checkout that cannot take their money.
    if config.stripe_secret.is_empty() || config.stripe_price_id.is_empty() {
        return Err(AppError::Internal(
            "Payments aren't switched on yet. Nothing has been charged.".into(),
        ));
    }

    // Back to the standalone console, not the Shopify dashboard. dashboard_url
    // points at the embedded Shopify admin, which is a confusing place to land
    // after paying for a product that has nothing to do with Shopify.
    let base = config.app_url.trim_end_matches('/');
    let form = [
        ("mode", "subscription".to_string()),
        ("line_items[0][price]", config.stripe_price_id.clone()),
        ("line_items[0][quantity]", "1".to_string()),
        ("customer_email", email),
        ("client_reference_id", account_id.to_string()),
        ("success_url", format!("{base}/app?paid=1")),
        ("cancel_url", format!("{base}/app")),
    ];

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let response = client
        .post("https://api.stripe.com/v1/checkout/sessions")
        .basic_auth(&config.stripe_secret, Some(""))
        .form(&form)
        .send()
        .and_then(|r| r.text())
        .map_err(|_| AppError::Internal("We couldn't reach the payment page. Try again shortly.".into()))?;

    let parsed: serde_json::Value = serde_json::from_str(&response)
        .map_err(|_| AppError::Internal("The payment page didn't come back as expected.".into()))?;

    let url = parsed["url"].as_str().ok_or_else(|| {
        // Surface what Stripe actually said. Swallowing it once already cost
        // an afternoon: the real message named a missing product tax code.
        let why = parsed["error"]["message"]
            .as_str()
            .unwrap_or("the payment page didn't come back as expected");
        tracing::warn!(stripe_error = %why, "stripe: checkout session refused");
        AppError::Internal(format!("Stripe couldn't start a checkout: {why}"))
    })?;

    Ok(format!("{{\"url\":\"{}\"}}", crate::telemetry::json_escape(url)).into_bytes())
}

/// `POST /webhooks/stripe` — the only thing that may change what someone is
/// paying.
pub fn handle_webhook(request: &mut Request, db: &Db, config: &Config) -> Result<Vec<u8>, AppError> {
    let signature = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Stripe-Signature"))
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default();

    let mut raw = Vec::new();
    let _ = request.as_reader().take(256 * 1024).read_to_end(&mut raw);

    let now_ms = crate::telemetry::now_millis();
    if !verify_signature(&raw, &signature, &config.stripe_webhook_secret, now_ms / 1000) {
        // Deliberately terse. An unverified caller learns nothing.
        return Err(AppError::Unauthorized("bad signature".into()));
    }

    let body = String::from_utf8_lossy(&raw);
    let Some(event) = parse_event(&body) else {
        tracing::warn!("stripe: could not parse a verified webhook body");
        return Ok(Vec::new());
    };

    // Which account this is about: the reference we set at checkout if it's
    // there, otherwise the Stripe customer we recorded the first time.
    let account_id = match (event.reference, event.customer.as_deref()) {
        (Some(id), _) => Some(id),
        (None, Some(c)) => db.account_by_stripe(c).ok().flatten(),
        _ => None,
    };

    let Some(account_id) = account_id else {
        // Nothing to attach it to. Answer 200 anyway -- retrying will not make
        // it attachable -- but say so, because silence here is how a paying
        // customer stays marked unpaid without anyone noticing.
        tracing::warn!(kind = %event.kind, "stripe: verified webhook matched no account");
        return Ok(Vec::new());
    };

    let status = match event.kind.as_str() {
        "checkout.session.completed" | "customer.subscription.created" | "invoice.paid" => "active",
        "customer.subscription.updated" => event.status.as_deref().unwrap_or("active"),
        "customer.subscription.deleted" => "cancelled",
        "invoice.payment_failed" => "past_due",
        other => {
            tracing::debug!(kind = %other, "stripe: event ignored");
            return Ok(Vec::new());
        }
    };

    // Writing the same status twice is harmless, which is what makes a
    // retried delivery safe.
    // How many stores the plan allows. Only set when the event actually
    // names a price -- an invoice doesn't, and guessing would downgrade a
    // multi-store customer on their next payment.
    let sites = event.price.as_deref().and_then(|p| {
        if !config.stripe_price_many.is_empty() && p == config.stripe_price_many {
            Some(MANY_SITES)
        } else if !config.stripe_price_agency.is_empty() && p == config.stripe_price_agency {
            Some(AGENCY_SITES)
        } else if !config.stripe_price_id.is_empty() && p == config.stripe_price_id {
            Some(1)
        } else {
            None
        }
    });

    let _ = db.set_subscription(
        account_id,
        event.customer.as_deref(),
        status,
        event.period_end.map(|s| s * 1000),
        sites,
        now_ms,
    );

    tracing::info!(account_id, kind = %event.kind, status, "stripe: subscription updated");
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(body: &[u8], secret: &str, t: i64) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(t.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
    }

    #[test]
    fn a_genuine_signature_passes_and_a_forged_one_does_not() {
        let body = br#"{"type":"invoice.paid"}"#;
        let now = 1_700_000_000;
        assert!(verify_signature(body, &sign(body, "whsec_test", now), "whsec_test", now));
        assert!(!verify_signature(body, &sign(body, "wrong_secret", now), "whsec_test", now));
        assert!(!verify_signature(body, "t=1,v1=deadbeef", "whsec_test", now));
        assert!(!verify_signature(body, "nonsense", "whsec_test", now));
    }

    #[test]
    fn a_captured_request_cannot_be_replayed_later() {
        let body = br#"{"type":"invoice.paid"}"#;
        let signed_at = 1_700_000_000;
        let header = sign(body, "whsec_test", signed_at);
        assert!(verify_signature(body, &header, "whsec_test", signed_at));
        // An hour later the same bytes must no longer be accepted.
        assert!(!verify_signature(body, &header, "whsec_test", signed_at + 3600));
    }

    #[test]
    fn a_changed_body_invalidates_the_signature() {
        let now = 1_700_000_000;
        let header = sign(br#"{"type":"invoice.paid"}"#, "whsec_test", now);
        assert!(!verify_signature(br#"{"type":"invoice.paid","x":1}"#, &header, "whsec_test", now));
    }

    #[test]
    fn with_no_secret_configured_nothing_verifies() {
        // Otherwise an unconfigured deployment would accept anything at all.
        let body = br#"{}"#;
        assert!(!verify_signature(body, &sign(body, "", 1), "", 1));
    }

    #[test]
    fn the_events_own_type_is_read_not_a_nested_one() {
        // This is the shape that actually broke it: a real checkout session
        // carries automatic_tax.liability.type = "stripe", which appears
        // before the event's own type. A string search finds the wrong one and
        // every payment is silently ignored.
        let b = r#"{"id":"evt_1","object":"event","data":{"object":{
            "id":"cs_test_1","object":"checkout.session",
            "automatic_tax":{"enabled":true,"liability":{"type":"stripe"}},
            "payment_method_types":["card"],
            "customer":"cus_123","client_reference_id":"14","status":"complete"
        }},"type":"checkout.session.completed"}"#;
        let e = parse_event(b).expect("parses");
        assert_eq!(e.kind, "checkout.session.completed", "must not read liability.type");
        assert_eq!(e.customer.as_deref(), Some("cus_123"));
        assert_eq!(e.reference, Some(14));
    }

    #[test]
    fn a_subscription_event_is_read_from_its_own_object() {
        let b = r#"{"object":"event","data":{"object":{
            "object":"subscription","customer":"cus_9","status":"past_due",
            "current_period_end":1700000000,"metadata":{"account_id":"22"}
        }},"type":"customer.subscription.updated"}"#;
        let e = parse_event(b).expect("parses");
        assert_eq!(e.kind, "customer.subscription.updated");
        assert_eq!(e.status.as_deref(), Some("past_due"));
        assert_eq!(e.period_end, Some(1700000000));
        // No client_reference_id on subscription events -- fall back to metadata.
        assert_eq!(e.reference, Some(22));
    }

    #[test]
    fn rubbish_does_not_panic() {
        assert!(parse_event("not json").is_none());
        assert!(parse_event("{}").is_none(), "an event with no type is not an event");
    }
}
