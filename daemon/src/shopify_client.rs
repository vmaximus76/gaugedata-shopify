use std::fmt;

use crate::config::Config;
use crate::models::AccessTokenResponse;

/// An error from an outbound Shopify call that, unlike a bare `reqwest::Error`,
/// carries the HTTP status **and the response body**. Shopify puts the real
/// reason for a 4xx (invalid token, app not approved, merchant approval
/// required, ...) in the body -- `reqwest::Error::error_for_status` throws
/// that away, which is why a plain "403 Forbidden" in the logs told us
/// nothing. `Display` renders `HTTP <status>: <body>`.
#[derive(Debug)]
pub struct ShopifyError {
    pub status: Option<u16>,
    pub body: String,
}

impl fmt::Display for ShopifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(code) => write!(f, "HTTP {code}: {}", self.body),
            None => write!(f, "{}", self.body),
        }
    }
}

impl std::error::Error for ShopifyError {}

impl From<reqwest::Error> for ShopifyError {
    fn from(e: reqwest::Error) -> Self {
        ShopifyError {
            status: e.status().map(|s| s.as_u16()),
            body: e.to_string(),
        }
    }
}

/// Kept as a constant rather than derived per-call so bumping it is a
/// one-line change; Shopify deprecates API versions roughly annually.
/// 2024-10's support window ended October 1, 2025 -- this had been sitting
/// past its sunset date for months, which is enough on its own to return
/// 403 on every Admin GraphQL call regardless of scopes or distribution
/// method. Bump this again around mid-2027 (2026-07 supports until
/// July 1, 2027).
const SHOPIFY_API_VERSION: &str = "2026-07";

/// Thin wrapper around outbound HTTP calls to Shopify. Kept separate from
/// oauth.rs/billing.rs so both can share one client and one place to extend
/// error handling (e.g. GraphQL calls added in a later phase).
pub struct ShopifyClient {
    http: reqwest::blocking::Client,
}

impl ShopifyClient {
    pub fn new() -> Self {
        ShopifyClient {
            http: reqwest::blocking::Client::new(),
        }
    }

    /// `POST /admin/oauth/access_token` -- exchanges a one-time authorization
    /// code (from the OAuth callback) for an **expiring** offline access
    /// token (`expiring=1`). Shopify no longer accepts non-expiring tokens
    /// from new public apps on the Admin API, so the response carries an
    /// `expires_in` (1h) and a `refresh_token` (90d).
    pub fn exchange_code_for_token(
        &self,
        config: &Config,
        shop_domain: &str,
        code: &str,
    ) -> Result<AccessTokenResponse, ShopifyError> {
        let url = format!("https://{shop_domain}/admin/oauth/access_token");
        let body = serde_json::json!({
            "client_id": config.shopify_api_key,
            "client_secret": config.shopify_api_secret,
            "code": code,
            "expiring": 1,
        });

        let resp = self.http.post(url).json(&body).send()?;
        Self::json_or_body_error(resp)
    }

    /// `POST /admin/oauth/access_token` with `grant_type=refresh_token` --
    /// trades the stored refresh token for a new access+refresh pair, no
    /// merchant interaction. Both new values must be persisted; the old
    /// refresh token is retired.
    pub fn refresh_offline_token(
        &self,
        config: &Config,
        shop_domain: &str,
        refresh_token: &str,
    ) -> Result<AccessTokenResponse, ShopifyError> {
        let url = format!("https://{shop_domain}/admin/oauth/access_token");
        let resp = self
            .http
            .post(url)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", config.shopify_api_key.as_str()),
                ("client_secret", config.shopify_api_secret.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ])
            .send()?;
        Self::json_or_body_error(resp)
    }

    /// Calls the shop's Admin GraphQL API.
    pub fn graphql(
        &self,
        shop_domain: &str,
        access_token: &str,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<serde_json::Value, ShopifyError> {
        let url = format!("https://{shop_domain}/admin/api/{SHOPIFY_API_VERSION}/graphql.json");
        let body = serde_json::json!({ "query": query, "variables": variables });

        let resp = self
            .http
            .post(url)
            .header("X-Shopify-Access-Token", access_token)
            .json(&body)
            .send()?;
        Self::json_or_body_error(resp)
    }

    /// On a non-2xx, reads the response body and returns it in a `ShopifyError`
    /// instead of discarding it. On 2xx, deserializes as `T`.
    fn json_or_body_error<T: serde::de::DeserializeOwned>(
        resp: reqwest::blocking::Response,
    ) -> Result<T, ShopifyError> {
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().unwrap_or_else(|e| format!("<body unreadable: {e}>"));
            return Err(ShopifyError {
                status: Some(status.as_u16()),
                body,
            });
        }
        resp.json::<T>().map_err(ShopifyError::from)
    }

    /// Builds the merchant-facing authorization URL for `/auth/install` to
    /// redirect to.
    pub fn authorize_url(config: &Config, shop_domain: &str, state: &str) -> String {
        format!(
            "https://{shop}/admin/oauth/authorize?client_id={key}&scope={scope}&redirect_uri={redirect}&state={state}",
            shop = shop_domain,
            key = percent_encode(&config.shopify_api_key),
            scope = percent_encode(&config.scopes),
            redirect = percent_encode(&format!("{}/auth/callback", config.app_url)),
            state = percent_encode(state),
        )
    }
}

/// Minimal percent-encoding, sufficient for the small, known character set
/// (API keys, comma-separated scopes, our own redirect URL, hex state
/// tokens) that actually flows through this function -- not a general-purpose
/// URL encoder.
fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
