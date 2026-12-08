use std::env;

#[derive(Clone)]
pub struct Config {
    pub port: u16,
    pub db_path: String,
    pub shopify_api_key: String,
    pub shopify_api_secret: String,
    /// The daemon's own public URL -- used only to build the OAuth
    /// redirect_uri (`{app_url}/auth/callback`) and webhook registration
    /// URLs. Not necessarily where the merchant-facing dashboard lives.
    pub app_url: String,
    /// Where the merchant actually lands after install (and what Shopify's
    /// Partner Dashboard "App URL" field should point at) -- the interface/
    /// dashboard's own URL. Defaults to `app_url` for convenience when
    /// they happen to be served from the same place, but in a real
    /// deployment these are typically two different services/tunnels.
    pub dashboard_url: String,
    /// Where the pasted line points -- the host that serves `/t.js`.
    ///
    /// Deliberately separate from `app_url`. This one URL is copied into a
    /// customer's own store page and can never be changed afterwards without
    /// breaking every shop that pasted it, so it must not be tied to wherever
    /// the console happens to live. Defaults to `app_url` when unset, which is
    /// the right answer for local development and for a single-host deploy.
    pub tracker_url: String,
    pub scopes: String,
    /// BigCommerce one-click connection (standalone SKU). Empty until set;
    /// with it unset the console keeps offering the manual steps instead,
    /// and the one-click route says so plainly.
    pub bigcommerce_client_id: String,
    pub bigcommerce_client_secret: String,
    /// Real-time alert email (Resend). Empty -- the default -- and alerts
    /// stay in the console: the toast always works, the courtesy copy is
    /// what needs the key.
    pub resend_api_key: String,
    pub mail_from: String,
    /// Google sign-in for the standalone console. Empty -- the default --
    /// and the console never shows the Google button and the route refuses.
    pub google_client_id: String,
    pub google_client_secret: String,
    /// Passed as `test` on every `appSubscriptionCreate` call. Defaults to
    /// `false`, and must stay false in production: charges created on a
    /// development store are test charges automatically, so nothing real can
    /// ever be billed there -- but a production store must always create a
    /// REAL charge. The previous default (`true` when the env var was unset)
    /// silently shipped test-only billing to production, where a test
    /// subscription can never actually charge the merchant. Set
    /// `BILLING_TEST_MODE=true` only for deliberate local billing-flow
    /// experiments.
    pub billing_test_mode: bool,
    /// Stripe, for the standalone SKU. Empty until set, and everything
    /// billing-related says so plainly rather than half-working: a shop must
    /// never reach a checkout that cannot take its money.
    pub stripe_secret: String,
    pub stripe_webhook_secret: String,
    pub stripe_price_id: String,
    /// The multi-store plan's price. Empty until set, and then the console
    /// simply doesn't offer that plan -- never a checkout that can't be paid.
    pub stripe_price_many: String,
    /// The agency rung: many stores, looked after for other people.
    pub stripe_price_agency: String,
    /// Where the marketing site lives. Someone who backs out of checkout goes
    /// back there, not into a console they have no account for.
    pub marketing_url: String,
    /// Days free before the first charge. Passed to Checkout explicitly --
    /// Stripe does not take it from the price -- and it must match whatever
    /// the plans page says out loud.
    pub trial_days: u32,
    /// Logins that don't pay: the owner's own, and anyone testing for them.
    /// Comma-separated. Each is created on boot with `owner_password` and is
    /// treated as having full access. Unset -- the normal case -- and no such
    /// account exists or can be made.
    ///
    /// These are comped accounts, not test scaffolding: they use the real
    /// product against real stores. Nothing about what they see is invented.
    pub owner_emails: Vec<String>,
    pub owner_password: String,
    /// Lets the store connection be walked through without a WooCommerce
    /// install. Never on for a customer.
    pub demo_connect: bool,
    /// AI insight engine: any OpenAI-compatible chat-completions endpoint.
    /// Defaults to OpenAI + gpt-4o-mini (the cheapest capable tier at
    /// ~$0.15/M input tokens); pointing AI_BASE_URL at Groq/DeepSeek/etc.
    /// works unchanged.
    pub ai_base_url: String,
    pub ai_api_key: String,
    pub ai_model: String,
    /// Shared secret gating `GET /admin/waitlist` -- there is no real admin
    /// auth in this app, so this is just a bearer string set out-of-band via
    /// Railway env vars. Left `None` (endpoint always 404s) if unset, since
    /// a default placeholder would otherwise leave the list world-readable.
    pub admin_token: Option<String>,
    /// Which product this deployment serves. The two SKUs run as separate
    /// services now, so each only answers its own routes. Unset means both,
    /// which is how the daemon behaved before the split -- narrowing is
    /// always something a deployment opts into, never a default.
    pub product: crate::product::Product,
}

impl Config {
    pub fn load() -> Self {
        // Ignore a missing .env -- it's expected in prod where real env vars are set directly.
        let _ = dotenvy::dotenv();

        let port: u16 = env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8080);

        let db_path = env::var("DB_PATH").unwrap_or_else(|_| "gaugedata.db".to_string());
        // Empty by default. Set SHOPIFY_SCOPES=read_products (see
        // .env.example) once the products/update webhook (product_sync.rs)
        // needs to actually receive deliveries -- Shopify requires the
        // matching data-access scope be granted before it will send that
        // topic.
        let scopes = env::var("SHOPIFY_SCOPES").unwrap_or_default();
        let app_url = env::var("APP_URL").unwrap_or_else(|_| format!("http://localhost:{port}"));
        let dashboard_url = env::var("DASHBOARD_URL").unwrap_or_else(|_| app_url.clone());
        let tracker_url = env::var("TRACKER_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| app_url.clone());

        let shopify_api_key = env::var("SHOPIFY_API_KEY").unwrap_or_else(|_| {
            tracing::warn!("SHOPIFY_API_KEY not set -- using dev placeholder, OAuth will not work against real Shopify");
            "dev-placeholder-key".to_string()
        });
        let shopify_api_secret = env::var("SHOPIFY_API_SECRET").unwrap_or_else(|_| {
            tracing::warn!("SHOPIFY_API_SECRET not set -- using dev placeholder, OAuth will not work against real Shopify");
            "dev-placeholder-secret".to_string()
        });

        let billing_test_mode = env::var("BILLING_TEST_MODE")
            .ok()
            .map(|v| v == "true")
            .unwrap_or(false);

        Config {
            port,
            db_path,
            shopify_api_key,
            shopify_api_secret,
            app_url,
            dashboard_url,
            tracker_url,
            scopes,
            bigcommerce_client_id: env::var("BIGCOMMERCE_CLIENT_ID").unwrap_or_default(),
            bigcommerce_client_secret: env::var("BIGCOMMERCE_CLIENT_SECRET").unwrap_or_default(),
            resend_api_key: env::var("RESEND_API_KEY").unwrap_or_default(),
            mail_from: env::var("MAIL_FROM").unwrap_or_default(),
            google_client_id: env::var("GOOGLE_CLIENT_ID").unwrap_or_default(),
            google_client_secret: env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default(),
            billing_test_mode,
            stripe_secret: env::var("STRIPE_SECRET").unwrap_or_default(),
            stripe_webhook_secret: env::var("STRIPE_WEBHOOK_SECRET").unwrap_or_default(),
            stripe_price_id: env::var("STRIPE_PRICE_ID").unwrap_or_default(),
            stripe_price_many: env::var("STRIPE_PRICE_MANY").unwrap_or_default(),
            stripe_price_agency: env::var("STRIPE_PRICE_AGENCY").unwrap_or_default(),
            marketing_url: env::var("MARKETING_URL")
                .unwrap_or_else(|_| "https://gaugedata.pro".to_string()),
            trial_days: env::var("TRIAL_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(3),
            owner_emails: env::var("OWNER_EMAIL")
                .unwrap_or_default()
                .split(',')
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            owner_password: env::var("OWNER_PASSWORD").unwrap_or_default(),
            demo_connect: env::var("DEMO_CONNECT").map(|v| v == "1" || v == "true").unwrap_or(false),
            ai_base_url: env::var("AI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".to_string()),
            ai_api_key: env::var("AI_API_KEY").unwrap_or_default(),
            ai_model: env::var("AI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string()),
            admin_token: env::var("ADMIN_TOKEN").ok().filter(|v| !v.is_empty()),
            product: crate::product::Product::from_env(env::var("PRODUCT").ok().as_deref()),
        }
    }

    /// A bare config for tests: nothing set, nothing enabled, nothing that
    /// reaches out anywhere.
    #[cfg(test)]
    pub fn test_config() -> Self {
        Self {
            port: 8080,
            db_path: ":memory:".to_string(),
            shopify_api_key: "test-key".to_string(),
            shopify_api_secret: "test-secret".to_string(),
            app_url: "http://localhost:8080".to_string(),
            dashboard_url: "http://localhost:8080".to_string(),
            tracker_url: "http://localhost:8080".to_string(),
            scopes: String::new(),
            bigcommerce_client_id: String::new(),
            bigcommerce_client_secret: String::new(),
            resend_api_key: String::new(),
            mail_from: String::new(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            billing_test_mode: true,
            stripe_secret: String::new(),
            stripe_webhook_secret: String::new(),
            stripe_price_id: String::new(),
            stripe_price_many: String::new(),
            stripe_price_agency: String::new(),
            marketing_url: "https://gaugedata.pro".to_string(),
            trial_days: 3,
            owner_emails: Vec::new(),
            owner_password: String::new(),
            demo_connect: false,
            ai_base_url: String::new(),
            ai_api_key: String::new(),
            ai_model: String::new(),
            admin_token: None,
            product: crate::product::Product::Both,
        }
    }
}
