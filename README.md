# GaugeData

Real-time store performance and search visibility for Shopify merchants — built as a **native embedded Shopify app**: it installs via Shopify OAuth, runs inside the Shopify Admin (App Bridge), authenticates with Shopify session tokens, and bills through the Shopify Billing API.

> **AI builders (Famous.ai, agents, contributors): read [`SPEC.md`](SPEC.md) first.** It is the canonical product map — dual-SKU strategy, verified status ledger, data contracts, front-end spec, roadmap, and ground rules. This README covers repo orientation only.

## Repository layout

| Path | What it is |
|---|---|
| `daemon/` | Rust backend ("gauged"): OAuth, session-token auth, telemetry ingest/read, Shopify webhooks (GDPR x3, `app_subscriptions/update`, `products/update`), Billing API (flat + capped usage), Admin GraphQL proxy, SQLite storage |
| `interface/` | Merchant dashboard: React 19 + Shopify Polaris, runs embedded in Shopify Admin via App Bridge |
| `frontend/` | Storefront tracker prototype (`useBinaryObserver` — CRC32-verified binary polling); read-side reference client |
| `extensions/gaugedata-tracker/` | Shopify theme app extension: app embed block + storefront tracker emitting `PAGE_VIEW` / `CART_ADD` / `CHECKOUT_START` / `CHECKOUT_ERROR` to the ingest API |
| `PRIVACY_POLICY.md` | Published privacy policy (GDPR webhook commitments) |

## Verified build status (September 2026)

**Built, tested, and working:**
- Shopify OAuth install flow — completed successfully against dev store `gaugedata-dev.myshopify.com` (Aug 5, 2026)
- App Bridge embedding + session-token (JWT HS256) authentication for all `/app/*` endpoints
- Billing API: `appSubscriptionCreate` with combined recurring + capped-usage line items, usage metering (`appUsageRecordCreate`), subscription lifecycle webhook; in-dashboard plan picker + `/billing/confirm` landing
- All 3 mandatory GDPR webhooks + `app/uninstalled` handling, HMAC-verified, idempotent via `webhook_log`
- `products/update` webhook ingestion and server-side Admin GraphQL proxy (`/app/products`)
- Dashboard wired to live telemetry (`useLiveMetrics` polls `/app/telemetry`; mock hook deleted)
- 31 unit tests, all passing (`cargo test` in `daemon/`)
- Theme app extension code complete (2026-09-01): `extensions/gaugedata-tracker/` + `GET /storefront/config` bootstrap endpoint + CORS preflight fix for `X-Gauge-Shop-Token`
- Compiled binaries + live SQLite DB (see setup below)

**Built but mocked (product not yet end-to-end):**
- "Search Engine Autopilot" broadcasts: webhook pipeline is real, the outbound push is a logged mock payload (`daemon/src/product_sync.rs`)

**Not yet done:**
- ~~Deploying the theme app extension~~ (deployed 2026-09-01, live on dev store; tracker verified injecting)
- Production hosting: ~~needed~~ done — Railway (daemon + dashboard), see SPEC §7.5
- Final pricing + `BILLING_TEST_MODE=false`, support email — tracked with full submission runbook in `APP_STORE_CHECKLIST.md`

## Development setup

Backend (`daemon/`):
```bash
cp .env.example .env   # fill in SHOPIFY_API_KEY/SECRET, APP_URL, DASHBOARD_URL, SHOPIFY_SCOPES=read_products
cargo run              # serves on :8080
cargo test             # 29 unit tests
```

Dashboard (`interface/`):
```bash
cp .env.example .env   # VITE_SHOPIFY_API_KEY (public client id), VITE_DAEMON_URL
npm install
npm run dev            # needs a tunnel (allowedHosts includes *.trycloudflare.com)
```

Embedded-admin development requires both services exposed via tunnels; `APP_URL` (daemon) receives OAuth callbacks and webhooks, `DASHBOARD_URL` (interface) is the Partner Dashboard "App URL". The dev CSP header `frame-ancestors https://admin.shopify.com https://*.myshopify.com` is set in `interface/vite.config.ts`.

`daemon/src/bin/simulate_traffic.rs` drives concurrent synthetic shopper sessions against the real ingest endpoint for pipeline testing.

## Key design decisions

- **Three token classes:** Admin API access token (server-only, permanent) · storefront tracking token (write-only, safe client-side) · App Bridge session tokens (~60 s JWT, public by design)
- **The browser never holds power:** all Shopify Admin API calls happen server-side behind session-token-verified endpoints
- **All webhook/requests HMAC-verified** (OAuth callback, webhook deliveries, session tokens) with constant-time comparison
- **No customer PII stored** — customer GDPR topics are acknowledged vacuously; `shop/redact` cascade-deletes the shop and all its data
- **Per-request panic isolation** (thread-per-request + `catch_unwind`, release profile `panic = "unwind"`)
