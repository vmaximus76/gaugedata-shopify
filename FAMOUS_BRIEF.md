# FAMOUS_BRIEF.md

Self-contained briefing for AI builders that cannot read repo files directly.
Paste the block below into the builder's chat at the start of each session.

---

You are building the front end for GaugeData, a real, partially-built product. This
briefing is your only specification — the connected repo (vmaximus76/gaugedata) is
where your OUTPUT goes, not a reference you can read. Follow this exactly.

THE PRODUCT
GaugeData shows merchants real-time store performance and search visibility in plain
business terms. Strategy: two SKUs on one engine — a Shopify-embedded app (priority 1,
the monetization path) and a standalone enterprise product (priority 2, the vision).

WHAT ALREADY EXISTS (do not rebuild any of it)
A Rust daemon handles: Shopify OAuth install, App Bridge session-token auth, telemetry
ingest and storage, all mandatory GDPR webhooks, and the Shopify Billing API (flat +
usage-based plans). 29/29 unit tests pass; it completed a real install on a Shopify dev
store in August 2026. The daemon's API is fixed — you consume it, you don't change it.
Your job is the front end: neither dashboard's UI has been properly designed or wired.

BUILD 1 — SHOPIFY EMBEDDED DASHBOARD (do this first; output in interface/)
Redesign + rewire the existing React/Vite app to App Store quality:
- Screens: three metric cards with circular gauges — Store Speed Health (ms latency),
  Live Shoppers Onsite, Checkout Pipeline Success (%) — plus a real-time traffic
  stream visualization, a "Search Engine Autopilot" on/off toggle with a Recent
  Activity Broadcasts ticker using the shop's real product names (max 6 entries),
  CSV export + printable speed-health summary, and a plan picker (Starter $19 /
  Growth $39 / Pro $79 — placeholders) redirecting via GET /billing/subscribe.
- Wiring: every API call sends "Authorization: Bearer <token>"; the token comes from
  window.shopify.idToken() (App Bridge) — cache it 50 seconds, refresh before its
  ~60s expiry. Poll GET /app/telemetry every 2s. It returns a 64-byte little-endian
  binary packet: magic "GAUG" @0 (4B), event id u64 @4, timestamp u64 @12, 40-byte
  payload @20, CRC32 @60 — recompute the CRC over bytes 20–59 and silently drop
  mismatches. GET /app/products returns JSON { "titles": [...] } — fetch once on
  mount. The current cards run on a local simulator (useMockDashboardData) — remove
  it and wire real data everywhere.
- Response handling as designed states, never error walls: 401 = outside Shopify
  Admin / no session (show an inert preview state), 404 = no events yet ("waiting
  for data"), 402 = subscription required (show the plan picker).
- Embed must-haves, non-negotiable: load
  https://cdn.shopify.com/shopifycloud/app-bridge.js; expose the app client id via
  <meta name="shopify-api-key">; serve with CSP "frame-ancestors
  https://admin.shopify.com https://*.myshopify.com;"; use Shopify Polaris so it
  feels native inside the Shopify Admin.

BUILD 2 — STANDALONE ENTERPRISE SHELL (after Build 1 is right; output in standalone/)
- Marketing landing page for GaugeData — the brand's public face: real-time store
  performance + search visibility, in plain business terms
- The app dashboard: same screens and metrics as Build 1, own brand chrome (no
  Polaris), plus a sign-in screen and an API-keys page (this SKU authenticates with
  login + API keys instead of Shopify OAuth), wired to the same daemon API

RULES
- Push code to the repo in interface/ (Build 1) and standalone/ (Build 2). Never put
  app code at the repo root; never modify daemon/ or frontend/.
- Never commit secrets: .env files and *.db must stay out of git.
- If you need a decision on: final pricing, enterprise buyer/pricing model, the v1
  standalone feature cut, which search networks the Autopilot pushes to, brand
  assets, or support email — ASK ME. Don't invent answers.
- You can't fully preview an embedded Shopify app in your sandbox; correctness comes
  from following the embed contract above. I test for real on my dev store.

Start by summarizing your build plan for Build 1 (screens, structure, wiring) and
wait for my confirmation before generating code.
