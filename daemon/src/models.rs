// Several fields aren't read yet -- they're consumed starting in the GDPR
// webhook / billing phases (shop/redact needs billing_status etc.), but the
// schema is designed to hold them from day one rather than migrating later.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Shop {
    pub id: i64,
    pub shop_domain: String,
    pub access_token: String,
    pub scopes: String,
    pub tracking_token: String,
    pub is_active: bool,
    pub billing_status: Option<String>,
    pub plan_name: Option<String>,
    pub installed_at: i64,
    pub uninstalled_at: Option<i64>,
    pub updated_at: i64,
    /// Unix seconds when `access_token` stops working. `None` = a legacy
    /// non-expiring token (Shopify no longer issues these to new public
    /// apps, but old rows may still have one).
    pub token_expires_at: Option<i64>,
    /// Exchanged for a fresh access token before expiry, without sending
    /// the merchant back through OAuth. `shprt_...`.
    pub refresh_token: Option<String>,
    /// Unix seconds when `refresh_token` itself stops working (~90 days).
    /// Past this, the merchant must reinstall.
    pub refresh_token_expires_at: Option<i64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Event {
    pub id: i64,
    pub shop_id: i64,
    pub payload: Vec<u8>,
    pub checksum_valid: bool,
    pub received_at: i64,
    /// Raw User-Agent string; parsed into device/browser at read time. We
    /// deliberately do not capture the visitor's IP address.
    pub user_agent: Option<String>,
}

/// Permission Registry row. `default_for` is the Scout-Mode baseline used
/// when a shop has no row yet.
#[derive(Debug, Clone, serde::Serialize)]
pub struct StoreSettings {
    pub shop_id: i64,
    pub autonomous_price_change: bool,
    pub autonomous_sale_push: bool,
    pub autonomous_seo_update: bool,
    pub autonomous_fill_seo: bool,
    pub autonomous_fill_alt: bool,
    pub scout_watch_spikes: bool,
    pub scout_check_links: bool,
    pub scout_mode_only: bool,
    pub search_console_onboarded: bool,
    pub updated_at: i64,
    pub updated_by: Option<String>,
}

impl StoreSettings {
    pub fn default_for(shop_id: i64) -> Self {
        StoreSettings {
            shop_id,
            autonomous_price_change: false,
            autonomous_sale_push: false,
            autonomous_seo_update: false,
            autonomous_fill_seo: false,
            autonomous_fill_alt: false,
            // Watching and telling is safe -- on by default. Acting and
            // link-crawling are opt-in.
            scout_watch_spikes: true,
            scout_check_links: false,
            // Safe default: GaugeData asks before doing anything.
            scout_mode_only: true,
            search_console_onboarded: false,
            updated_at: 0,
            updated_by: None,
        }
    }
}

/// Scout-feed alert with an approve/dismiss lifecycle.
#[allow(dead_code)]
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub id: i64,
    pub shop_id: i64,
    pub session_id: Option<String>,
    pub severity: String,
    pub alert_type: String,
    pub title: String,
    pub detail: String,
    pub recommended_action_json: String,
    pub status: String,
    pub created_at: i64,
    pub resolved_by: Option<String>,
    pub resolved_at: Option<i64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub actor: String,
    pub action: String,
    pub reason: Option<String>,
    pub payload_json: Option<String>,
    pub created_at: i64,
}

/// Response body of Shopify's `POST /admin/oauth/access_token` -- covers
/// both the authorization-code exchange and the refresh-token grant. The
/// expiry fields are absent for a legacy non-expiring token and present
/// once `expiring=1` (or a refresh) is used.
#[derive(Debug, serde::Deserialize)]
pub struct AccessTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub scope: String,
    /// Seconds until `access_token` expires (3600 for expiring offline).
    pub expires_in: Option<i64>,
    pub refresh_token: Option<String>,
    /// Seconds until `refresh_token` expires (7776000 = 90 days).
    pub refresh_token_expires_in: Option<i64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct BillingSubscription {
    pub id: i64,
    pub shop_id: i64,
    pub shopify_subscription_gid: Option<String>,
    /// The GID of the subscription's usage-pricing line item -- required by
    /// `appUsageRecordCreate`, which bills against a specific line item, not
    /// the subscription as a whole.
    pub usage_line_item_gid: Option<String>,
    /// The plan *key* (e.g. "starter"), not the display name -- used to look
    /// up the `PlanDefinition` for quota/pricing at usage-metering time.
    pub plan_key: String,
    pub status: String,
    pub capped_amount_cents: i64,
    pub usage_balance_cents: i64,
    /// How many of the shop's events have already been accounted for by
    /// billing (either within quota or already charged as overage) --
    /// prevents re-billing the same events on a later metering pass.
    pub reported_event_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}
