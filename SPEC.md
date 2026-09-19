# GaugeData — Product & Architecture Specification

> **AI builders (Famous.ai, coding agents, contributors): read this file first.**
> This is the canonical map of what GaugeData is, what exists, what is mocked, and what gets built next. The design below is intentional — including the dual-SKU strategy. Execute against it; do not reinvent it. When the plan changes, update this file in the same change.

| | |
|---|---|
| **Owner** | Founder (vmaximus) |
| **Status** | Verified against codebase & live DB — September 1, 2026 |
| **Companion docs** | `README.md` (repo orientation), `PRIVACY_POLICY.md` (data handling commitments) |

---

## 1. Product vision

GaugeData delivers **real-time store performance and search visibility in plain business terms**: live speed health, live shopper counts, checkout pipeline success, and an automated feed of catalog changes to search networks — no analytics-jargon dashboards, no data tables to dig through.

**Two SKUs, one engine — this is the strategy, not an accident:**

| SKU | Origin | Status | Purpose |
|---|---|---|---|
| **Standalone enterprise product** | Original design | Core engine exists; identity/billing/shell not built | The complete product |
| **Shopify embedded app** | Pivot | Platform layer built, tested, dev-store connected | Fastest path to prove worth and reach paying merchants |

The Shopify SKU ships first. The standalone SKU reuses the same telemetry engine, tenant model, and component library with different identity, billing, and front-end chrome. **Do not fork the engine.**

---

## 2. Verified status ledger (September 2026)

### Working and tested — 30/30 unit tests pass (`cargo test` in `daemon/`)

| Capability | Evidence |
|---|---|
| Shopify OAuth install flow | Completed against dev store `gaugedata-dev.myshopify.com` on 2026-08-05; shop row with live access token in DB |
| App Bridge embedding + session-token auth | `daemon/src/session_token.rs`, `interface/src/lib/authenticatedFetch.ts` |
| Billing API: flat + capped-usage subscriptions, usage metering, lifecycle webhook | `daemon/src/billing.rs` |
| All 3 mandatory GDPR webhooks, HMAC-verified, idempotent | `daemon/src/webhooks.rs` |
| `products/update` webhook + server-side Admin GraphQL proxy | `daemon/src/product_sync.rs`, `daemon/src/products.rs` |
| Telemetry ingest → SQLite → authenticated read API | `daemon/src/telemetry.rs`, exercised by `daemon/src/bin/simulate_traffic.rs` |
| Dashboard wired to live telemetry (mock hook deleted) | `interface/src/hooks/useLiveMetrics.ts` polls `/app/telemetry`, derives card metrics from real events |
| In-dashboard plan picker + subscribe flow | `interface/src/components/PlanPicker.tsx` → `POST /app/billing/subscribe` (session-token auth) → Shopify confirmation URL |
| `/billing/confirm` return landing | `daemon/src/billing.rs` — Billing API `returnUrl` no longer 404s |
| `app/uninstalled` webhook (registered at install) | Marks shop inactive; data purge stays `shop/redact`'s job |

### In progress (local, not deployed) — richer activity feed + UI polish

| Item | Evidence |
|---|---|
| Activity feed rows carry real detail | `/app/events` now returns broken-out `kind`, `detail` (page / product id / search term), `visitor`, `source` (Search/Social/Link/Direct), `device`, `browser`. `events.user_agent` column added (idempotent migration); parsed at read time by `telemetry::describe_user_agent` / `parse_event_payload`. **No IP address is captured or stored** — deliberate, EU/GDPR posture (`PRIVACY_POLICY.md` updated). |
| Tracker source tag | `extensions/gaugedata-tracker` sends a 2-letter source tag (`se`/`so`/`li`/`di`); daemon also accepts the legacy 1-letter form. Needs `shopify app deploy` to take effect on the dev store. |
| Feed drill-down | `ActivityFeed` rows expand to that visitor's full session path. |
| Button consistency | every in-page action is a Polaris `<Button>`, one style; disclosure toggles bordered w/ chevron; no plain-text links. |
| Session-token 401 trickle fixed | 30s clock-skew leeway in `session_token.rs`; `authenticatedFetch` refetches token + retries once on 401. |

### Shipped 2026-09-03 (control plane — Scout / Human-in-the-Loop / Permission Registry)

| Item | Evidence |
|---|---|
| Permission Registry | `store_settings` table; `GET/POST /app/settings` ([daemon/src/control.rs](daemon/src/control.rs)); per-store autonomous toggles + global `scout_mode_only` kill-switch, all default off |
| Scout alert feed | `ai_alerts` table with pending→approved/dismissed lifecycle; `GET /app/alerts`, `POST /app/alerts/act`; `/app/insights` now persists each suggestion as a deduped pending alert |
| Audit log | append-only `audit_log` table; `GET /app/audit`; every setting change + alert decision + dispatched action writes a row |
| Multi-page dashboard | `interface/` split into 5 routed pages (Live / Activity / Alerts / Control Room / Visibility) via react-router + App Bridge `<ui-nav-menu>`; same Polaris look, `SectionBar` styling unchanged |

Remaining for this track: **Phase 2** — real Shopify mutation execution behind a rate-limited, idempotent background worker + `session_state.human_intervened` per-session flag + defense-in-depth re-check at execution time. Still needs the `write_products` scope bump + reinstall.

### Built but mocked (finish these — do not rebuild them)

| Item | Reality |
|---|---|
| Search Engine Autopilot | Webhook pipeline is real; outbound push is a **logged mock payload** in `product_sync.rs` (blocked on founder decision #4: which networks to feed) |

### Shipped 2026-09-01 (theme app extension + launch hygiene)

| Item | Evidence |
|---|---|
| Theme app extension (storefront events) | `extensions/gaugedata-tracker/` — app embed block + tracker JS emitting `PAGE_VIEW`, `CART_ADD:SKU`, `CHECKOUT_START`, `CHECKOUT_ERROR`; bootstraps via `GET /storefront/config` |
| `/storefront/config` endpoint | `telemetry.rs::handle_storefront_config` (active shops only, `.myshopify.com` validated) + unit test |
| CORS preflight fix | `router.rs` OPTIONS allow-list now includes `X-Gauge-Shop-Token` (storefront POSTs previously would have failed preflight) |
| Production CSP header | Daemon responses carry `frame-ancestors https://admin.shopify.com https://*.myshopify.com`; Vite dev host already had it — prod host must repeat it |

### Not built

- Deploying the extension to the dev store (requires `shopify app deploy` with the partner account — pending founder login)
- Real search-network push (founder decision #4), final pricing (#1) + `BILLING_TEST_MODE=false` (#1), support email (#6), enterprise identity/billing/shell

---

## 3. System architecture (as built)

| Component | Stack | Role |
|---|---|---|
| `daemon/` (crate `gauged`) | Rust, tiny_http, reqwest, rusqlite (SQLite) | OAuth, auth verification, telemetry ingest/read, webhooks, Billing API, Admin GraphQL proxy. Thread-per-request with per-request panic isolation |
| `interface/` | React 19, Vite, Shopify Polaris | Merchant dashboard, embedded in Shopify Admin via App Bridge |
| `frontend/` | React prototype | Storefront tracker (`useBinaryObserver`): CRC-verified binary polling; the contract for the future theme app extension |

Data store: SQLite, four tables — `shops`, `events` (FK cascade), `billing_subscriptions`, `webhook_log`.

### 3.1 Install flow (Shopify SKU)

1. Merchant installs → `GET /auth/install?shop=…` validates the `*.myshopify.com` domain, issues a single-use 300s state nonce
2. Redirect to Shopify authorize screen (`read_products` scope)
3. `GET /auth/callback` — state nonce check, then HMAC-SHA256 verification over the sorted query, then one-time code exchanged for a permanent access token
4. Shop row upserted; `app_subscriptions/update` + `products/update` webhooks registered best-effort
5. 302 to `{DASHBOARD_URL}/?shop=…&host=…` — App Bridge initializes from `host`

---

## 4. Data contracts — the API the front end consumes

### 4.1 Endpoints

| Endpoint | Method | Auth | Returns |
|---|---|---|---|
| `/` | POST | `X-Gauge-Shop-Token` header | Ingest one 40-byte event → `ACK` (text); `402` when grace period expired without active subscription |
| `/` | GET | `?token=` query | Latest event as a 64-byte binary packet; `404` when no events yet |
| `/app/telemetry` | GET | `Authorization: Bearer <session token>` | Same 64-byte packet |
| `/app/products` | GET | `Authorization: Bearer <session token>` | JSON `{ "titles": ["…", …] }` — first 10 active product titles |
| `/auth/install`, `/auth/callback` | GET | Shopify OAuth | Redirects |
| `/billing/subscribe?shop&token&plan` | GET | Tracking token | 302 to Shopify confirmation URL |
| `/app/billing/subscribe?plan` | POST | Session token (Bearer) | JSON `{ "confirmationUrl": ... }` — the embedded dashboard's subscribe path |
| `/billing/confirm?shop` | GET | Public | Post-approval landing page back into the dashboard |
| `/storefront/config?shop=` | GET | Public (shop domain) | JSON `{ "token", "endpoint" }` — theme app extension bootstrap |
| `/webhooks/*` (6 topics) | POST | Shopify HMAC | `OK` |

Front-end error handling contract: `401` = not inside Shopify Admin (or expired session) → show inert/placeholder state, never crash; `404` = no events yet → "waiting for data"; `402` = subscription required.

### 4.2 Telemetry packet (64 bytes, little-endian)

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | Magic `0x47415547` ("GAUG") |
| 4 | 8 | Event ID (u64) |
| 12 | 8 | Timestamp (u64, ms since epoch) |
| 20 | 40 | Payload (opaque, zero-padded) |
| 60 | 4 | CRC32 (IEEE 802.3, poly `0xEDB88320`) of bytes 20–59 |

Clients must recompute the CRC and silently drop mismatches (see `frontend/src/hooks/useBinaryObserver.js`).

### 4.3 Token classes (three, by design — never merge them)

| Token | Holder | Lifetime | Exposure |
|---|---|---|---|
| Admin API access token | Daemon only | Permanent | Never leaves the server |
| Tracking token (`X-Gauge-Shop-Token`) | Storefront script | Permanent, stable across reinstalls | Client-safe, write-only |
| App Bridge session token | Dashboard iframe | ~60 s (HS256 JWT: `dest`, `aud`, `exp`) | Public by design; fetch via `window.shopify.idToken()`, cache 50 s |

### 4.4 Plans (PLACEHOLDER figures — final pricing is an open decision)

| Plan | Flat / 30 days | Included events | Per-event overage | Usage cap |
|---|---|---|---|---|
| Starter | $19 | 1,000 | $0.010 | $50 |
| Growth | $39 | 10,000 | $0.005 | $150 |
| Pro | $79 | 50,000 | $0.002 | $400 |

Ingest gating: allowed while a subscription is `active` **or** within a 3-day post-install grace period; otherwise `402`.

---

## 5. Target architecture — the dual-SKU refactor

The core is already platform-neutral; Shopify lives in four adapter modules. Keep that boundary explicit:

| Layer | Shared core (exists) | Shopify adapter (exists) | Enterprise adapter (to build) |
|---|---|---|---|
| Data plane | Ingest, `events` store, packet protocol, tenant model, quota counting, cascade deletion | — | — |
| Identity | Tenant resolution | `oauth.rs` + `session_token.rs` | OIDC/SAML SSO or email+password; API keys for ingest |
| Monetization | "Is this tenant allowed to ingest" gate | `billing.rs` (Billing API) | Stripe (or license keys) |
| Integrations | Event ingestion from any source | `product_sync.rs`, search feeds | Generic product-feed/API ingestors |
| Front end | Gauge/ticker/export components | `interface/` (Polaris, embedded) | `standalone/` shell + marketing site |

Two refactorings make it real (both are seams, not rewrites):

1. **Auth seam** — `/app/*` handlers currently verify Shopify JWTs directly. Invert to *verify request → resolve tenant*, with Shopify JWT and enterprise session/API-key as interchangeable implementations.
2. **Billing seam** — `is_ingest_allowed` becomes the interface; Shopify Billing and Stripe sit behind it.

---

## 6. Front-end specification (what Famous builds)

**Division of labor: the daemon backend is done and tested — do not rebuild it.** Famous owns front-end execution: the standalone shell primarily, and the Polaris dashboard's layout/wiring polish.

**Repo layout convention:** `interface/` = Shopify embedded dashboard (Polaris). `standalone/` = enterprise shell (Famous's generated app belongs here — not repo root, which holds `daemon/`, `interface/`, `frontend/`, docs). Shared React components should be portable (no Shopify imports outside `interface/`).

### 6.1 Pages (Shopify SKU — multi-page as of 2026-09-03)

Routed via react-router (`interface/src/pages/`), surfaced in Admin through App Bridge `<ui-nav-menu>` and an in-app `Tabs` bar. Every page keeps the `SectionBar` colored-header + `Card padding="0"` style.

1. **Live** (`/`) — top metric row (three `MetricCard` + `CircularGauge` rings: *Store Speed Health*, *Live Shoppers Onsite*, *Checkout Pipeline Success*) + Real-Time Traffic Stream + latest-activity glance
2. **Activity** (`/activity`) — plain-English weekly report (`WeeklySummaryCard`) + full filterable event history (`ActivityHistory`) + CSV/PDF export
3. **Alerts** (`/alerts`) — the Scout feed: pending AI suggestions with severity badge + one-click Approve / Dismiss (`useAlerts`), plus the manual "compose a special" (`ActPanel`)
4. **Control Room** (`/control`) — Scout Mode Only kill-switch, the three autonomous-action toggles (`useSettings` → Permission Registry), the audit log viewer (`useAudit`), and the plan picker
5. **Visibility** (`/visibility`) — Search Engine Autopilot on/off + *Recent Activity Broadcasts* ticker

Exports (activity CSV + printable Speed Health summary, `interface/src/lib/exportReport.ts`) stay in the `Page` header action group.

### 6.2 Wire-up contract (DONE — shipped 2026-09-01)

- `useLiveMetrics` polls `/app/telemetry` every 2 s and derives the card metrics from real events; `useShopProducts` fetches once on mount; the mock hook (`useMockDashboardData`) is deleted
- All calls go through `authenticatedFetch` (Bearer session token, 50 s cache)
- Outside Shopify Admin: no token exists → the dashboard shows a preview-mode banner instead of an error wall; 404 renders a "waiting for data" state

### 6.3 Shopify embed must-haves (non-negotiable or the app won't load in Admin)

- Load `https://cdn.shopify.com/shopifycloud/app-bridge.js`; expose the app client id via `<meta name="shopify-api-key">`
- Serve with `Content-Security-Policy: frame-ancestors https://admin.shopify.com https://*.myshopify.com;`
- Polaris look-and-feel for the embedded SKU so it reads native to Admin

---

## 7. Roadmap

**Founder directive (2026-09-01): the action loop is the product, not an add-on.**
Real-time telemetry exists so the merchant can *do something about it* from inside the app:
AI-assisted actions (push a sale, adjust SEO/titles, respond to checkout-error spikes) dispatched
to search engines via Shopify writes. Observing without acting is a dead dashboard. The build
order below reflects that: A → data truth (done), **A+ → the Act panel** (next), then submission.

**Shopify track (ship first):**
- **A — Product truth:** ~~wire dashboard to live telemetry~~ (done 2026-09-01); ~~ship theme app extension (storefront events)~~ (done 2026-09-01); `GET /app/events` history feed (done 2026-09-01)
- **A+ — The Act panel (founder priority):** ~~AI insight surface~~ (done 2026-09-01: `GET /app/insights`, OpenAI-compatible provider via `AI_BASE_URL`/`AI_MODEL`/`AI_API_KEY`, default gpt-4o-mini, 10-min per-shop cache, rule-based fallback, `POST /app/actions` records approved actions). Remaining: real execution via Admin GraphQL `productUpdate` — requires `write_products` scope (reinstall) + setting the provider key
- **B — Launch hygiene:** ~~`/billing/confirm` route; `app/uninstalled` handling~~ (done 2026-09-01); final pricing + `BILLING_TEST_MODE=false`; support email; billing-cycle anchoring to Shopify's period boundary. ~~Production CSP header~~ (done 2026-09-01, daemon + Railway nginx)
- **C — Submission & scale:** hardening (outbound HTTP timeouts, rate limits), load test (SQLite concurrency), App Store listing, review

**Enterprise track (founder priority after Shopify launch, 2026-09-02):**
The standalone SKU installs on ANY website (WordPress, WooCommerce, custom, static) via one
script snippet. Founder positioning (verbatim intent): *"these sites are just sitting there not
getting found — GaugeData brings them up to date on the internet without them changing anything."*
**Lead feature = the full schema-markup bucket**: stale sites have zero structured data and no app
ecosystem to add it; GaugeData emits a complete JSON-LD @graph (site, org, products, search action)
hosted on their GaugeData URL plus in-page injection — instant modern-search readiness. Real-time
telemetry + AI actions ride along on the same snippet.

Build plan (mostly seams, per §5 — do not fork the engine):
1. Universal tracker: `extensions/gaugedata-tracker` JS is already platform-agnostic; swap the
   app-embed bootstrap for a one-line `<script src="https://app.gaugedata.app/t.js" data-site-key=…>`
   snippet; `/storefront/config` resolves by site key instead of shop domain
2. Identity seam: email/password auth (argon2) + API keys for ingest; `is_ingest_allowed` unchanged
3. Billing seam: Stripe subscriptions behind the same gate
4. SEO graph without Admin GraphQL: sitemap.xml crawler + WooCommerce REST detection builds the
   @graph for non-Shopify sites (the one genuinely new engineering piece)
5. `standalone/` shell (Famous) reusing the shared component library; marketing site at gaugedata.app
6. Multi-site org view later

---

## 7.5 Infrastructure (stable as of 2026-09-01)

Both SKUs' Shopify-track services run on Railway (project `gaugedata`, IaC in `.railway/railway.ts`):
- daemon `gaugedata` → https://api.gaugedata.app (volume `/data`, SQLite)
- dashboard `dashboard` → https://dash.gaugedata.app (nginx static, CSP)
- Local ngrok/cloudflared tunnels retired. Submission checklist: `APP_STORE_CHECKLIST.md`.

## 8. Open decisions — founder input required

| # | Decision | Notes |
|---|---|---|
| 1 | Final plan pricing | Current figures are explicit placeholders (`billing.rs`) |
| 2 | Enterprise target buyer & pricing model | Seat-based? Site-based? Self-host option? |
| 3 | v1 standalone feature cut | Minimum: metrics + ingest API + autopilot? |
| 4 | Search networks for the real push | Which engines/partners does Autopilot actually feed? |
| 5 | Brand assets for standalone shell | Logo/wordmark exist for GaugeData; full design system TBD |
| 6 | Support email | Privacy policy currently says "to be added" — required for App Store listing |

---

## 9. Ground rules for AI builders

1. **Read this file before generating anything.** When unsure, prefer this document over inferred assumptions.
2. **The Rust daemon is authoritative and tested — extend it, don't replace it.**
3. **Never commit secrets.** `.env`, `*.db`, build artifacts are gitignored — keep them that way. Credentials live in the local `.env` only.
4. Front-end output lands in `interface/` (Shopify SKU) or `standalone/` (enterprise SKU) — never scatter app code at repo root.
5. After any change that alters what's built vs. mocked, update the status ledger in §2 and `README.md` in the same commit.
6. Preserve the three-token security model and the "browser never holds power" rule (§4.3): the Admin API access token never reaches client code.
