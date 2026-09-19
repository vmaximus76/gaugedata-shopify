//! Which product a route belongs to.
//!
//! GaugeData ships as two things from one codebase: the embedded Shopify app
//! and the standalone SKU that runs on any cart. They are deployed as two
//! separate services now, so each one should answer only its own routes --
//! the standalone host has no business offering Shopify's OAuth, and the
//! Shopify host has no business serving the standalone console.
//!
//! This is a routing decision, not a security boundary. The real protections
//! are unchanged and still enforced per request: HMAC on Shopify webhooks,
//! session tokens on `/app/*`, Stripe signatures on `/webhooks/stripe`. What
//! this removes is dead surface -- endpoints answering on a host where they
//! can never do anything useful, which is confusing to operate and needless
//! to expose.
//!
//! Default is `Both`, which is exactly how the daemon behaved before this
//! existed. A deployment only narrows when it explicitly says so, so an
//! unset variable can never take a live route away.

use tiny_http::Method;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Product {
    /// The embedded Shopify app and nothing else.
    Shopify,
    /// The cart-agnostic standalone SKU and nothing else.
    Standalone,
    /// Everything -- the original behaviour, and the default.
    Both,
}

impl Product {
    /// Read from `PRODUCT`. Anything unrecognised means `Both`, because an
    /// unreadable value must never silently take routes off a live service.
    pub fn from_env(raw: Option<&str>) -> Product {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("shopify") => Product::Shopify,
            Some("standalone") => Product::Standalone,
            _ => Product::Both,
        }
    }
}

/// Who a given route belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Shopify,
    Standalone,
    /// Served everywhere -- the privacy policy, and anything a browser asks
    /// for unprompted.
    Shared,
}

/// Classify one request.
///
/// Ordering matters in two places and both are deliberate:
///
/// - `/app` exactly is the standalone console; `/app/...` is the Shopify
///   dashboard's API. One character apart, opposite owners.
/// - `/webhooks/stripe` is the standalone's; every other `/webhooks/...` is
///   Shopify's.
pub fn owner(method: &Method, path: &str) -> Owner {
    // The standalone console is exactly "/app". Checked before the prefix
    // rule below, which would otherwise swallow it.
    if path == "/app" {
        return Owner::Standalone;
    }
    if path == "/webhooks/stripe" {
        return Owner::Standalone;
    }

    match path {
        // The mark, and the pages it is asked for from. Both products are
        // GaugeData and both wear it.
        "/privacy"
        | "/terms"
        | "/about"
        | "/favicon.ico"
        | "/favicon-32.png"
        | "/apple-touch-icon.png"
        | "/apple-touch-icon-precomposed.png"
        | "/logo.svg" => Owner::Shared,

        // ---- standalone ----
        "/scan" | "/t.js" | "/t" | "/site" | "/g" | "/feed" | "/live" | "/today" | "/account"
        | "/account/signup" | "/account/signin" | "/account/signout" | "/billing/checkout"
        | "/account/password" | "/account/forgot" | "/account/reset" | "/account/providers"
        | "/account/google/start" | "/account/google/callback"
        | "/subscribe" | "/welcome" | "/welcome/info" | "/plans"
        | "/products" | "/actions" | "/site/forget" | "/account/forget"
        | "/rehearse/visitors" => Owner::Standalone,

        p if p.starts_with("/scout") || p.starts_with("/offer") || p == "/dismissed" => Owner::Standalone,

        // ---- shopify ----
        "/" | "/waitlist" | "/storefront/config" | "/seo/store.js" | "/auth/install"
        | "/auth/callback" | "/billing/confirm" | "/pricing" | "/review" | "/entry"
        | "/media/app_review_flow.mp4" => Owner::Shopify,

        other => {
            if other.starts_with("/connect/") {
                Owner::Standalone
            } else if other.starts_with("/app/")
                || other.starts_with("/auth/")
                || other.starts_with("/webhooks/")
                || other.starts_with("/admin/")
                || other.starts_with("/proxy/")
                || other.starts_with("/billing/")
                || other.starts_with("/embed")
                || other.starts_with("/assets/")
            {
                Owner::Shopify
            } else {
                // Unknown paths stay shared so they reach the router's own
                // 404 rather than being decided here. Whatever this is, it
                // is not a route either product owns.
                let _ = method;
                Owner::Shared
            }
        }
    }
}

/// Should this deployment answer this route at all?
pub fn serves(product: Product, method: &Method, path: &str) -> bool {
    match (product, owner(method, path)) {
        (Product::Both, _) | (_, Owner::Shared) => true,
        (Product::Shopify, Owner::Shopify) => true,
        (Product::Standalone, Owner::Standalone) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDALONE_ROUTES: &[&str] = &[
        "/app",
        "/scan",
        "/t.js",
        "/t",
        "/site",
        "/g",
        "/feed",
        "/live",
        "/today",
        "/account",
        "/account/signup",
        "/account/signin",
        "/account/signout",
        "/account/password",
        "/account/forgot",
        "/account/reset",
        "/account/providers",
        "/account/google/start",
        "/account/google/callback",
        "/billing/checkout",
        "/webhooks/stripe",
        "/connect/woo",
        "/connect/woo/done",
        "/connect/woo/callback",
        "/connect/status",
        "/connect/forget",
        "/connect/keys",
        "/connect/woo/rehearse",
        "/rehearse/visitors",
        "/scout",
        "/scout/setting",
        "/scout/run",
        "/scout/review",
        "/offer",
        "/offer/live",
        "/offer/targets",
        "/dismissed",
        "/offer/stop",
        "/subscribe",
        "/welcome",
        "/welcome/info",
        "/plans",
    ];

    const SHOPIFY_ROUTES: &[&str] = &[
        "/",
        "/waitlist",
        "/storefront/config",
        "/seo/store.js",
        "/auth/install",
        "/auth/callback",
        "/billing/confirm",
        "/entry",
        "/pricing",
        "/review",
        "/media/app_review_flow.mp4",
        "/app/telemetry",
        "/app/events",
        "/app/discount",
        "/app/shop",
        "/app/summary",
        "/app/insights",
        "/app/settings",
        "/app/alerts",
        "/app/alerts/act",
        "/app/audit",
        "/app/actions",
        "/app/products",
        "/app/installed",
        "/app/billing/subscribe",
        "/admin/waitlist",
        "/admin/diag",
        "/admin/reset-shop",
        "/admin/clear-activity",
        "/admin/activate-pixel",
        "/admin/purge-discounts",
        "/proxy/anything",
        "/webhooks/app/uninstalled",
        "/webhooks/app_subscriptions/update",
        "/webhooks/compliance",
        "/webhooks/customers/data_request",
        "/webhooks/customers/redact",
        "/webhooks/products/update",
        "/webhooks/shop/redact",
    ];

    #[test]
    fn every_route_is_claimed_by_exactly_one_product() {
        for p in STANDALONE_ROUTES {
            assert_eq!(owner(&Method::Get, p), Owner::Standalone, "{p} should be standalone");
        }
        for p in SHOPIFY_ROUTES {
            assert_eq!(owner(&Method::Get, p), Owner::Shopify, "{p} should be shopify");
        }
    }

    #[test]
    fn the_two_products_never_claim_the_same_route() {
        for s in STANDALONE_ROUTES {
            assert!(!SHOPIFY_ROUTES.contains(s), "{s} is claimed by both lists");
        }
    }

    #[test]
    fn the_console_and_the_dashboard_api_are_one_character_apart() {
        // The exact hazard this module exists to get right.
        assert_eq!(owner(&Method::Get, "/app"), Owner::Standalone);
        assert_eq!(owner(&Method::Get, "/app/telemetry"), Owner::Shopify);
    }

    #[test]
    fn both_products_wear_the_mark() {
        for path in ["/privacy", "/terms", "/about", "/favicon.ico", "/favicon-32.png", "/apple-touch-icon.png"] {
            assert_eq!(owner(&Method::Get, path), Owner::Shared, "{path}");
            assert!(serves(Product::Shopify, &Method::Get, path), "{path}");
            assert!(serves(Product::Standalone, &Method::Get, path), "{path}");
        }
    }

    #[test]
    fn the_consoles_own_reads_are_the_standalones() {
        // These were reaching the shared fallback, so the Shopify host
        // answered them too -- dead surface, which is what this module is for.
        assert_eq!(owner(&Method::Get, "/products"), Owner::Standalone);
        assert_eq!(owner(&Method::Get, "/actions"), Owner::Standalone);
        assert!(!serves(Product::Shopify, &Method::Get, "/products"));
        assert!(!serves(Product::Shopify, &Method::Get, "/actions"));
    }

    #[test]
    fn stripe_is_the_one_webhook_that_is_not_shopifys() {
        assert_eq!(owner(&Method::Post, "/webhooks/stripe"), Owner::Standalone);
        assert_eq!(owner(&Method::Post, "/webhooks/shop/redact"), Owner::Shopify);
    }

    #[test]
    fn a_standalone_deployment_refuses_shopifys_routes_and_vice_versa() {
        assert!(!serves(Product::Standalone, &Method::Get, "/auth/install"));
        assert!(!serves(Product::Standalone, &Method::Post, "/webhooks/shop/redact"));
        assert!(serves(Product::Standalone, &Method::Get, "/scan"));

        assert!(!serves(Product::Shopify, &Method::Get, "/scan"));
        assert!(!serves(Product::Shopify, &Method::Get, "/t.js"));
        assert!(serves(Product::Shopify, &Method::Get, "/auth/install"));
    }

    #[test]
    fn the_privacy_policy_is_served_everywhere() {
        for p in [Product::Shopify, Product::Standalone, Product::Both] {
            assert!(serves(p, &Method::Get, "/privacy"));
        }
    }

    #[test]
    fn both_is_the_default_and_takes_nothing_away() {
        // An unset or unreadable variable must never narrow a live service.
        assert_eq!(Product::from_env(None), Product::Both);
        assert_eq!(Product::from_env(Some("")), Product::Both);
        assert_eq!(Product::from_env(Some("nonsense")), Product::Both);
        for p in STANDALONE_ROUTES.iter().chain(SHOPIFY_ROUTES) {
            assert!(serves(Product::Both, &Method::Get, p), "{p} must still serve");
        }
    }

    #[test]
    fn the_variable_is_read_forgivingly() {
        assert_eq!(Product::from_env(Some("Standalone")), Product::Standalone);
        assert_eq!(Product::from_env(Some("  SHOPIFY ")), Product::Shopify);
    }
}
