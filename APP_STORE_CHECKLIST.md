# GaugeData — Shopify App Store Submission Checklist

> Status verified against the codebase and live deployment on 2026-09-01.
> Sources: [App Store requirements](https://shopify.dev/docs/apps/launch/shopify-app-store/app-store-requirements),
> [Best practices](https://shopify.dev/apps/launch/shopify-app-store/best-practices).

## 1. Technical requirements

| Requirement | Status | Evidence / Gap |
|---|---|---|
| HTTPS hosting, valid SSL | ✅ Done | Railway: `api.gaugedata.app` (daemon) + `dash.gaugedata.app` (dashboard) |
| OAuth install flow (Shopify-hosted) | ✅ Done | `oauth.rs` — install/callback, HMAC verification, state nonce |
| Session-token auth for embedded app | ✅ Done | `session_token.rs` (HS256 JWT), all `/app/*` endpoints |
| Embedded via App Bridge, CSP `frame-ancestors` | ✅ Done | App Bridge in `interface/`; CSP on daemon responses + nginx |
| GDPR mandatory webhooks ×3, HMAC-verified, idempotent | ✅ Done | `webhooks.rs`, verified by unit tests |
| `app/uninstalled` webhook | ✅ Done | Marks shop inactive at install-time registration |
| Billing through Shopify Billing API only | ✅ Done | `billing.rs` flat + capped usage; no off-platform payment |
| Stable app URLs (no localhost/tunnels) | ✅ Done | Railway domains; ngrok/cloudflared retired |
| Uptime/monitoring before review | ⚠️ Recommended | Add Railway uptime alerts (5-min setup, do at submission) |

## 2. Data & privacy

| Requirement | Status | Evidence / Gap |
|---|---|---|
| Request only needed scopes | ✅ Done | `read_products` today |
| **`write_products` scope for the Act panel** | 🔲 Pending decision | Needed for real price/SEO actions; add + reinstall before enabling execution. Reviewers ask why each scope is needed — "merchant-approved product edits" is the justification |
| Privacy policy URL (public) | ✅ Done | Served by the daemon at `GET /privacy` (`PAGE_PRIVACY` in `router.rs`) → `https://api.gaugedata.app/privacy`. Also `standalone/marketing/privacy.html` for `gaugedata.app`. Contact address filled in: `support@gaugedata.app`. |
| Data deletion honored within 30 days | ✅ Done | `shop/redact` cascade-deletes all shop data |
| No PII in telemetry payloads | ✅ Done | Events carry kinds/paths/variant IDs only — no names, emails, IPs |
| Protected customer data fields | ✅ N/A | We store no customer objects at all |

## 3. App listing assets (founder-owned)

| Requirement | Status | Notes |
|---|---|---|
| App name + tagline | ✅ | "GaugeData — Real-time store pulse & search push" |
| Icon 1200×1200 png | ✅ | `interface/src/assets/app-icon-1200.png` (from the 2500² master `App_Icon.png`). Upload in Partner Dashboard → App listing. No rounded corners — Shopify masks it. |
| Screenshots (3–5, 1600×900) | 🔲 | Take from live dev-store dashboard once UI is final |
| Demo video (optional, strong for review) | 🔲 | 30–60s: install → live dots → act panel |
| App description + category | 🔲 | Suggest: Analytics / Marketing. Draft below |
| Support email **required** | ✅ Done | `support@gaugedata.app` — set in Partner Dashboard app listing; also in `PRIVACY_POLICY.md`, the hosted privacy pages, and the marketing footer. Mailbox must be live before submission. |
| Pricing on listing = Billing API plans | 🔲 | Final pricing decision below |

## 4. Pricing recommendation (market-anchored, decision #1)

Competitor set (2026-09): MIDA $9.90–44.90 · Propel Replay $9.90–39.90 · Lucky Orange $19–39 · Peek! $29+ · Peel $499+.

**Recommendation — raised floor, ~2x steps, meter only commerce events (2026-09-11 decision):**

| Plan | Price | Included cart & checkout events / 30 days | Positioning |
|---|---|---|---|
| Starter | **$19/mo** | 1,000 | The real floor, not a decoy. Above MIDA/Propel entry on purpose — GaugeData acts, it doesn't just watch |
| Growth | **$39/mo** | 10,000 | Top of Lucky Orange's band while including what they don't have — the plan most merchants pick |
| Pro | **$79/mo** | 50,000 | Above LO's top tier; justified by the Real-Time Action panel + Scout, which none of them have |

**Why the floor moved off $9.99 (2026-09-11):** billable events are cart adds + checkout
starts + checkout errors, which is *anti-correlated* with the best-fit customer. A
high-ticket, low-volume store (furniture, jewelry, B2B) may generate 150 commerce events
a month while getting the most value per event of anyone on the platform — one saved
$3,000 sale. Under volume metering that merchant sits on the entry tier permanently, so
the entry tier is where the price has to be right. Raising Pro is the weakest lever: the
merchant who lands there is the high-volume, low-ticket store that gets the least out of
live discounts. Also note prices are far easier to lower after launch than to raise —
existing Shopify subscriptions must re-approve a new charge — so the floor is set high
deliberately.

**Billing unit = cart adds + checkout starts + checkout errors only.** Page views, searches, and
collection browsing are tracked but never metered (`Db::count_billable_events_since`). This was a
correction: metering raw page views (the original code) put any real store past Starter in days and
made the tiers indefensible. Metering commerce signal ties the quota to how much business the store
actually does — a merchant can look at "1,000" and know roughly which tier fits.
The usage cap only limits the *bill*; ingest is never cut off at the cap (`is_ingest_allowed` checks
subscription/grace only), so data collection continues even in overage.

3-day free trial on all plans at submission — long enough to see the dashboard populate and a real-time action fire, short enough to convert quickly (there is no free tier). Nothing in the product needs to accumulate: telemetry is live from the first visitor, and Scout runs upkeep every 6h / link scans every 24h (`scout.rs`), so a 3-day trial gets ~12 upkeep passes and 3 link scans. A short clock also keeps the merchant attentive, which the merchant-initiated discount flow depends on.
The differentiator (real-time actions) sits above the $39 ceiling every analytics competitor stops at — GaugeData is priced at that ceiling rather than under it, because it is not competing with the watchers on price.

## 5. Submission-day runbook

1. Flip `BILLING_TEST_MODE=false` (Railway env) + set final pricing in `billing.rs`
2. Add `write_products` + `write_discounts` scopes in Partner Dashboard → reinstall on dev store → verify Act panel executes (including a real discount from "Send a special")
3. Set support email in Partner Dashboard + privacy policy URL
4. Upload icon/screenshots, submit for review (typical turnaround: 3–10 business days)
5. During review: keep Railway services running; reviewers install on their own dev store

## Known gaps that will draw reviewer questions (prepare answers)

- ~~Actions are preview-mode~~ — resolved 2026-09-04. All three Act-panel actions execute for real: `seo_update` (metafield touch → sitemap re-crawl), `sale_push` (live storefront banner via the tracker extension, 48h auto-expiry), `price_adjust` (real `productVariantsBulkUpdate`, exact-handle-only so a truncated target fails closed instead of mutating the wrong product). Scout's approve flow now replays the same execution path. See `daemon/src/actions.rs` and `daemon/src/control.rs`.
- ~~`sale_push` is a banner, not a discount code~~ — reversed 2026-09-04: it now creates a real, automatic, storefront-wide Shopify discount (`write_discounts` scope, `discountAutomaticBasicCreate`) plus a live banner (countdown + real shopper count) announcing it. A banner claiming a discount that wasn't actually applied at checkout was a trust problem, not a shortcut worth keeping. **Needs `write_discounts` added in Partner Dashboard and a reinstall on the dev store before it's testable** — bundle this into runbook step 2 below, same reinstall as `write_products`.
- **Search push framing** — copy must say "updates your Shopify product data so search engines re-index" (true), NOT "submits to Google" (we don't control Google).
- Checkout events rely on theme heuristics — fine, but don't claim "100% checkout accuracy" in listing copy.
