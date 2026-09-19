use std::io::Cursor;
use std::time::{SystemTime, UNIX_EPOCH};

use tiny_http::{Header, Request, Response};

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::models::Shop;
use crate::oauth;
use crate::shopify_client::ShopifyClient;
use crate::webhooks;

pub const APP_SUBSCRIPTIONS_UPDATE: &str = "app_subscriptions/update";

/// Merchants get this long after install before ingest is gated on having an
/// active paid subscription -- lets them try the core feature before being
/// asked to pay, which Shopify's review process expects.
const GRACE_PERIOD_SECS: i64 = 3 * 24 * 60 * 60;

/// Placeholder figures pending an actual business/pricing decision -- these
/// exist to make the combined flat+usage billing mechanism concrete and
/// testable, not as final pricing.
///
/// `included_events` counts only *billable* events -- cart adds and checkout
/// activity (see `Db::count_billable_events_since`). Page views, searches,
/// and collection browsing are tracked but never metered, so the quota
/// tracks a store's commerce volume rather than its raw traffic.
pub struct PlanDefinition {
    pub key: &'static str,
    pub name: &'static str,
    pub flat_price_dollars: f64,
    pub included_events: i64,
    pub price_per_event_dollars: f64,
    pub capped_amount_dollars: f64,
    /// Billed once a year rather than every 30 days. The annual plans are the
    /// monthly ones times ten -- two months free -- with a quota and a cap
    /// scaled by twelve, so a merchant is never worse off for paying up front.
    ///
    /// Nothing else in the metering cares: `try_report_usage` counts billable
    /// events since the subscription was created and weighs them against the
    /// plan's quota and cap, with no 30-day boundary anywhere in it. A longer
    /// term is a bigger quota, not different arithmetic.
    pub annual: bool,
}

impl PlanDefinition {
    /// What Shopify calls the recurring interval.
    fn interval(&self) -> &'static str {
        if self.annual { "ANNUAL" } else { "EVERY_30_DAYS" }
    }

    /// How to describe the billing period to a merchant reading the terms.
    fn period_words(&self) -> &'static str {
        if self.annual { "per year" } else { "per 30 days" }
    }
}

/// Free trial length, in days, applied to the flat recurring charge of every
/// plan. Shopify does not bill the merchant until the trial elapses.
pub const TRIAL_DAYS: i64 = 3;

pub const PLANS: &[PlanDefinition] = &[
    PlanDefinition {
        key: "starter",
        name: "Starter",
        flat_price_dollars: 19.0,
        included_events: 1_000,
        price_per_event_dollars: 0.01,
        capped_amount_dollars: 50.0,
        annual: false,
    },
    PlanDefinition {
        key: "growth",
        name: "Growth",
        flat_price_dollars: 39.0,
        included_events: 10_000,
        price_per_event_dollars: 0.005,
        capped_amount_dollars: 150.0,
        annual: false,
    },
    PlanDefinition {
        key: "pro",
        name: "Pro",
        flat_price_dollars: 79.0,
        included_events: 50_000,
        price_per_event_dollars: 0.002,
        capped_amount_dollars: 400.0,
        annual: false,
    },
    PlanDefinition {
        key: "starter_annual",
        name: "Starter (yearly)",
        flat_price_dollars: 190.0,
        included_events: 12_000,
        price_per_event_dollars: 0.01,
        capped_amount_dollars: 600.0,
        annual: true,
    },
    PlanDefinition {
        key: "growth_annual",
        name: "Growth (yearly)",
        flat_price_dollars: 390.0,
        included_events: 120_000,
        price_per_event_dollars: 0.005,
        capped_amount_dollars: 1_800.0,
        annual: true,
    },
    PlanDefinition {
        key: "pro_annual",
        name: "Pro (yearly)",
        flat_price_dollars: 790.0,
        included_events: 600_000,
        price_per_event_dollars: 0.002,
        capped_amount_dollars: 4_800.0,
        annual: true,
    },
];

pub fn find_plan(key: &str) -> Option<&'static PlanDefinition> {
    PLANS.iter().find(|p| p.key == key)
}

fn dollars_to_cents(dollars: f64) -> i64 {
    (dollars * 100.0).round() as i64
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_secs() as i64
}

/// True if the shop is allowed to keep ingesting telemetry: either it has an
/// actively-billed subscription, or it's still within the post-install
/// grace period.
pub fn is_ingest_allowed(shop: &Shop) -> bool {
    if shop.billing_status.as_deref() == Some("active") {
        return true;
    }
    now_secs() < shop.installed_at + GRACE_PERIOD_SECS
}

/// `POST /app/billing/subscribe?plan=...` — the dashboard's entry point into
/// the subscription flow, authenticated with an App Bridge session token.
/// Billing must never be reachable with the shop's tracking token: that one
/// is served to every storefront visitor by `/storefront/config`, so anyone
/// viewing the shop could mint subscription approval links for it.
/// Returns JSON `{ "confirmationUrl": ... }`
/// rather than a redirect: session tokens ride on `fetch()` calls, not
/// top-level navigations, so the dashboard fetches this endpoint and then
/// sends the merchant's browser to Shopify's confirmation page itself.
pub fn handle_app_subscribe(
    request: &mut Request,
    config: &Config,
    db: &Db,
    client: &ShopifyClient,
) -> Result<Vec<u8>, AppError> {
    let shop = crate::telemetry::authenticate_session_token(request, db, config)?;

    let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
    let params = oauth::parse_query(query);
    let plan_key = params
        .get("plan")
        .ok_or_else(|| AppError::BadRequest("missing plan".into()))?;
    let plan = find_plan(plan_key).ok_or_else(|| AppError::BadRequest("unknown plan".into()))?;

    let (gid, usage_line_item_gid, confirmation_url) =
        create_subscription(&shop, config, client, plan)?;

    db.insert_pending_subscription(
        shop.id,
        &gid,
        usage_line_item_gid.as_deref(),
        plan.key,
        dollars_to_cents(plan.capped_amount_dollars),
        now_secs(),
    )?;

    serde_json::to_vec(&serde_json::json!({ "confirmationUrl": confirmation_url }))
        .map_err(|e| AppError::Internal(format!("failed to serialize confirmation url: {e}")))
}

/// `GET /billing/confirm?shop=...` — the Billing API `returnUrl` landing
/// after the merchant approves or declines the charge. A minimal page that
/// lands them back in the dashboard; the subscription's actual status
/// arrives via the `app_subscriptions/update` webhook, not here, so nothing
/// is mutated based on this visit.
pub fn handle_confirm(query: &str, config: &Config) -> Result<Response<Cursor<Vec<u8>>>, AppError> {
    let params = oauth::parse_query(query);
    let shop = params.get("shop").cloned().unwrap_or_default();

    // Back into the app *inside* admin, not to dashboard_url directly: this
    // page is reached at the top level (the confirmation screen can't be
    // framed), and the dashboard is an embedded app -- opened standalone it
    // has no App Bridge host and never gets a session token. Anything but a
    // valid shop domain gets the bare dashboard URL, which is all we can
    // build without one.
    let dashboard_link = if crate::oauth::is_valid_shop_domain(&shop) {
        crate::oauth::embedded_app_url(config, &shop)
    } else {
        config.dashboard_url.clone()
    };

    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <title>GaugeData - Subscription</title>\
         <style>body{{font-family:-apple-system,'Segoe UI',sans-serif;display:flex;\
         align-items:center;justify-content:center;height:100vh;margin:0;color:#1a1a1a;\
         background:#fafafa}}.c{{text-align:center}}a{{color:#1284ba}}</style></head>\
         <body><div class=\"c\"><h1>Subscription updated</h1>\
         <p>Thanks -- your plan status will be reflected in the dashboard shortly.</p>\
         <p><a href=\"{dashboard_link}\">Return to GaugeData</a></p></div></body></html>"
    );

    let mut response = Response::from_string(html);
    if let Ok(header) = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]) {
        response.add_header(header);
    }
    Ok(response)
}

/// Calls `appSubscriptionCreate` with two line items: a flat recurring
/// charge, and a capped usage charge for overage beyond the plan's included
/// event quota. Returns (subscription gid, usage line item gid, confirmation URL).
fn create_subscription(
    shop: &Shop,
    config: &Config,
    client: &ShopifyClient,
    plan: &PlanDefinition,
) -> Result<(String, Option<String>, String), AppError> {
    const MUTATION: &str = r#"
        mutation AppSubscriptionCreate($name: String!, $lineItems: [AppSubscriptionLineItemInput!]!, $returnUrl: URL!, $test: Boolean, $trialDays: Int) {
          appSubscriptionCreate(name: $name, lineItems: $lineItems, returnUrl: $returnUrl, test: $test, trialDays: $trialDays) {
            userErrors { field message }
            confirmationUrl
            appSubscription {
              id
              lineItems {
                id
                plan {
                  pricingDetails {
                    __typename
                  }
                }
              }
            }
          }
        }
    "#;

    let return_url = format!(
        "{}/billing/confirm?shop={}",
        config.app_url, shop.shop_domain
    );
    let overage_terms = format!(
        "${:.3} per cart or checkout event beyond {} included {} (page views are not metered)",
        plan.price_per_event_dollars,
        plan.included_events,
        plan.period_words()
    );

    let line_items = serde_json::json!([
        {
            "plan": {
                "appRecurringPricingDetails": {
                    "price": { "amount": plan.flat_price_dollars, "currencyCode": "USD" },
                    "interval": plan.interval()
                }
            }
        },
        {
            "plan": {
                "appUsagePricingDetails": {
                    "cappedAmount": { "amount": plan.capped_amount_dollars, "currencyCode": "USD" },
                    "terms": overage_terms
                }
            }
        }
    ]);

    let variables = serde_json::json!({
        "name": plan.name,
        "lineItems": line_items,
        "returnUrl": return_url,
        "test": config.billing_test_mode,
        "trialDays": TRIAL_DAYS,
    });

    let response = client
        .graphql(&shop.shop_domain, &shop.access_token, MUTATION, variables)
        .map_err(|e| AppError::Internal(format!("billing GraphQL call failed: {e}")))?;

    let result = &response["data"]["appSubscriptionCreate"];
    let user_errors = result["userErrors"].as_array().cloned().unwrap_or_default();
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "Shopify billing error: {user_errors:?}"
        )));
    }

    let gid = result["appSubscription"]["id"]
        .as_str()
        .ok_or_else(|| AppError::Internal("missing appSubscription.id in response".into()))?
        .to_string();
    let confirmation_url = result["confirmationUrl"]
        .as_str()
        .ok_or_else(|| AppError::Internal("missing confirmationUrl in response".into()))?
        .to_string();

    let usage_line_item_gid = result["appSubscription"]["lineItems"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["plan"]["pricingDetails"]["__typename"] == "AppUsagePricing")
        .and_then(|item| item["id"].as_str())
        .map(str::to_string);

    Ok((gid, usage_line_item_gid, confirmation_url))
}

/// Registers the `app_subscriptions/update` webhook so Shopify actually
/// delivers status changes to `/webhooks/app_subscriptions/update` -- unlike
/// the 3 GDPR webhooks (configured directly in the Partner Dashboard), this
/// is a regular webhook topic that has to be subscribed via the API.
/// Best-effort: called right after OAuth token exchange; logs and moves on
/// on failure rather than blocking the merchant's install.
pub fn register_subscription_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) {
    if let Err(e) = try_register_subscription_webhook(shop_domain, access_token, config, client) {
        tracing::warn!(%shop_domain, error = %e, "failed to register app_subscriptions/update webhook");
    }
}

fn try_register_subscription_webhook(
    shop_domain: &str,
    access_token: &str,
    config: &Config,
    client: &ShopifyClient,
) -> Result<(), AppError> {
    const MUTATION: &str = r#"
        mutation RegisterSubscriptionWebhook($topic: WebhookSubscriptionTopic!, $webhookSubscription: WebhookSubscriptionInput!) {
          webhookSubscriptionCreate(topic: $topic, webhookSubscription: $webhookSubscription) {
            webhookSubscription { id }
            userErrors { field message }
          }
        }
    "#;

    let callback_url = format!("{}/webhooks/app_subscriptions/update", config.app_url);
    let variables = serde_json::json!({
        "topic": "APP_SUBSCRIPTIONS_UPDATE",
        "webhookSubscription": { "callbackUrl": callback_url, "format": "JSON" }
    });

    let response = client
        .graphql(shop_domain, access_token, MUTATION, variables)
        .map_err(|e| {
            AppError::Internal(format!("webhook registration GraphQL call failed: {e}"))
        })?;

    let user_errors = response["data"]["webhookSubscriptionCreate"]["userErrors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "Shopify webhook registration error: {user_errors:?}"
        )));
    }

    Ok(())
}

/// `POST /webhooks/app_subscriptions/update` -- Shopify's notification that
/// a subscription's status changed (merchant approved/declined/cancelled,
/// or it expired/froze for non-payment). Keeps `shops.billing_status` (used
/// by `is_ingest_allowed`) in sync.
pub fn handle_subscription_update_webhook(
    request: &mut Request,
    config: &Config,
    db: &Db,
) -> Result<Vec<u8>, AppError> {
    let verified = webhooks::verify_and_extract(request, config)?;

    let payload: serde_json::Value = serde_json::from_slice(&verified.raw_body)
        .map_err(|e| AppError::BadRequest(format!("invalid webhook JSON: {e}")))?;

    let gid = payload["app_subscription"]["admin_graphql_api_id"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest("missing admin_graphql_api_id".into()))?;
    let status = payload["app_subscription"]["status"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest("missing status".into()))?
        .to_lowercase();

    let payload_json = String::from_utf8_lossy(&verified.raw_body).into_owned();
    let now = now_secs();

    let is_fresh = db.record_webhook_received(
        &verified.webhook_id,
        &verified.shop_domain,
        APP_SUBSCRIPTIONS_UPDATE,
        &payload_json,
        now,
    )?;
    if is_fresh {
        db.sync_subscription_status(gid, &status, now)?;
        db.mark_webhook_processed(&verified.webhook_id, now)?;
        tracing::info!(shop_domain = %verified.shop_domain, %status, "subscription status updated");
    }

    Ok(b"OK".to_vec())
}

/// Pure calculation of whether a new usage-overage charge should be reported
/// to Shopify, and how much. `None` means nothing new to charge -- either no
/// new events since the last check, still within quota, or already at the
/// merchant-approved cap. No I/O, fully unit-testable.
fn compute_overage_charge(
    total_events_in_cycle: i64,
    already_reported_events: i64,
    quota: i64,
    price_per_event_cents_x1000: i64,
    usage_balance_cents_x1000: i64,
    capped_amount_cents_x1000: i64,
) -> Option<i64> {
    let newly_seen = total_events_in_cycle - already_reported_events;
    if newly_seen <= 0 {
        return None;
    }

    let over_before = (already_reported_events - quota).max(0);
    let over_after = (total_events_in_cycle - quota).max(0);
    let newly_billable_events = over_after - over_before;
    if newly_billable_events <= 0 {
        return None;
    }

    let raw_charge = newly_billable_events * price_per_event_cents_x1000;
    let remaining_headroom = (capped_amount_cents_x1000 - usage_balance_cents_x1000).max(0);
    let charge = raw_charge.min(remaining_headroom);

    if charge <= 0 {
        None
    } else {
        Some(charge)
    }
}

/// Called after every successful telemetry ingest. The common case is a
/// cheap local `COUNT(*)` against an indexed column; an outbound call to
/// Shopify only happens on the rare request that actually crosses into new
/// billable overage. Best-effort: failures are logged, not propagated, since
/// a metering hiccup shouldn't fail the merchant's telemetry ingest.
pub fn report_usage_if_needed(shop: &Shop, db: &Db, client: &ShopifyClient) {
    if let Err(e) = try_report_usage(shop, db, client) {
        tracing::warn!(shop_domain = %shop.shop_domain, error = %e, "usage metering check failed");
    }
}

fn try_report_usage(shop: &Shop, db: &Db, client: &ShopifyClient) -> Result<(), AppError> {
    let Some(sub) = db.find_latest_subscription_for_shop(shop.id)? else {
        return Ok(()); // no subscription yet -- nothing to meter
    };
    if sub.status != "active" {
        return Ok(());
    }
    let Some(plan) = find_plan(&sub.plan_key) else {
        return Ok(());
    };
    let Some(usage_line_item_gid) = sub.usage_line_item_gid.clone() else {
        return Ok(());
    };

    // Approximation of "this billing cycle" -- anchored to the
    // subscription's own creation time. See `count_events_since`'s doc
    // comment for why this isn't the real Shopify billing-period boundary.
    // Only cart + checkout events are metered; page views are free.
    let since_millis = sub.created_at * 1000;
    let total_events = db.count_billable_events_since(shop.id, since_millis)?;

    let price_per_event_cents_x1000 = (plan.price_per_event_dollars * 100_000.0).round() as i64;
    let charge_x1000 = compute_overage_charge(
        total_events,
        sub.reported_event_count,
        plan.included_events,
        price_per_event_cents_x1000,
        sub.usage_balance_cents * 1000,
        sub.capped_amount_cents * 1000,
    );

    let Some(charge_cents_x1000) = charge_x1000 else {
        return Ok(());
    };
    let charge_cents = charge_cents_x1000 / 1000;
    if charge_cents <= 0 {
        return Ok(());
    }

    report_usage_to_shopify(shop, client, &usage_line_item_gid, charge_cents, plan)?;

    db.record_usage_reported(
        sub.id,
        total_events,
        sub.usage_balance_cents + charge_cents,
        now_secs(),
    )?;
    Ok(())
}

fn report_usage_to_shopify(
    shop: &Shop,
    client: &ShopifyClient,
    usage_line_item_gid: &str,
    charge_cents: i64,
    plan: &PlanDefinition,
) -> Result<(), AppError> {
    const MUTATION: &str = r#"
        mutation AppUsageRecordCreate($subscriptionLineItemId: ID!, $price: MoneyInput!, $description: String!) {
          appUsageRecordCreate(subscriptionLineItemId: $subscriptionLineItemId, price: $price, description: $description) {
            userErrors { field message }
            appUsageRecord { id }
          }
        }
    "#;

    let variables = serde_json::json!({
        "subscriptionLineItemId": usage_line_item_gid,
        "price": { "amount": charge_cents as f64 / 100.0, "currencyCode": "USD" },
        "description": format!("Telemetry overage beyond {} plan quota", plan.name),
    });

    let response = client
        .graphql(&shop.shop_domain, &shop.access_token, MUTATION, variables)
        .map_err(|e| AppError::Internal(format!("usage record GraphQL call failed: {e}")))?;

    let user_errors = response["data"]["appUsageRecordCreate"]["userErrors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !user_errors.is_empty() {
        return Err(AppError::Internal(format!(
            "Shopify usage billing error: {user_errors:?}"
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_monthly_plan_has_a_yearly_twin_that_is_a_better_deal() {
        for monthly in PLANS.iter().filter(|p| !p.annual) {
            let annual = find_plan(&format!("{}_annual", monthly.key))
                .unwrap_or_else(|| panic!("{} has no yearly twin", monthly.key));

            // Two months free. Shopify rejects a yearly price at or above
            // twelve times the monthly one, and a merchant paying a year up
            // front should not be subsidising us.
            assert!(
                annual.flat_price_dollars < monthly.flat_price_dollars * 12.0,
                "{} yearly must undercut twelve monthly payments",
                annual.key
            );
            assert_eq!(annual.flat_price_dollars, monthly.flat_price_dollars * 10.0);

            // A year's quota and cap, not a month's -- otherwise the annual
            // buyer burns through the included events in the first month and
            // pays overage for the other eleven.
            assert_eq!(annual.included_events, monthly.included_events * 12);
            assert_eq!(annual.capped_amount_dollars, monthly.capped_amount_dollars * 12.0);
            assert_eq!(annual.price_per_event_dollars, monthly.price_per_event_dollars);

            assert_eq!(annual.interval(), "ANNUAL");
            assert_eq!(monthly.interval(), "EVERY_30_DAYS");
        }
    }

    #[test]
    fn under_quota_produces_no_charge() {
        assert_eq!(
            compute_overage_charge(500, 0, 1_000, 100, 0, 1_000_000),
            None
        );
    }

    #[test]
    fn crossing_quota_charges_only_the_overage() {
        // 1200 total, quota 1000 -> 200 events over, at 100 (cents x1000) each
        assert_eq!(
            compute_overage_charge(1_200, 0, 1_000, 100, 0, 1_000_000),
            Some(20_000)
        );
    }

    #[test]
    fn further_overage_only_charges_the_newly_seen_portion() {
        // Already reported up to 1200 (200 over quota already billed).
        // Now at 1500 -> 500 over quota total, 300 newly billable.
        assert_eq!(
            compute_overage_charge(1_500, 1_200, 1_000, 100, 20_000, 1_000_000),
            Some(30_000)
        );
    }

    #[test]
    fn charge_is_capped_by_remaining_headroom() {
        // Raw charge would be huge; capped_amount only leaves 500 (x1000) of headroom.
        assert_eq!(
            compute_overage_charge(100_000, 0, 1_000, 100, 0, 500),
            Some(500)
        );
    }

    #[test]
    fn already_at_cap_produces_no_further_charge() {
        assert_eq!(
            compute_overage_charge(100_000, 0, 1_000, 100, 500, 500),
            None
        );
    }

    #[test]
    fn no_new_events_produces_no_charge() {
        assert_eq!(
            compute_overage_charge(500, 500, 1_000, 100, 0, 1_000_000),
            None
        );
    }

    #[test]
    fn grace_period_allows_ingest_before_billing_is_set_up() {
        let shop = test_shop(None, now_secs() - 60);
        assert!(
            is_ingest_allowed(&shop),
            "fresh install must be allowed within the grace period"
        );
    }

    #[test]
    fn expired_grace_period_without_active_billing_blocks_ingest() {
        let shop = test_shop(None, now_secs() - GRACE_PERIOD_SECS - 60);
        assert!(!is_ingest_allowed(&shop));
    }

    #[test]
    fn active_billing_always_allows_ingest_regardless_of_install_age() {
        let shop = test_shop(
            Some("active".to_string()),
            now_secs() - GRACE_PERIOD_SECS - 60,
        );
        assert!(is_ingest_allowed(&shop));
    }

    fn test_shop(billing_status: Option<String>, installed_at: i64) -> Shop {
        Shop {
            id: 1,
            shop_domain: "test.myshopify.com".to_string(),
            access_token: "tok".to_string(),
            scopes: "read_orders".to_string(),
            tracking_token: "track".to_string(),
            is_active: true,
            billing_status,
            plan_name: None,
            installed_at,
            uninstalled_at: None,
            updated_at: installed_at,
            token_expires_at: None,
            refresh_token: None,
            refresh_token_expires_at: None,
        }
    }
}
