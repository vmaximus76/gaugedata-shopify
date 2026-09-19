# GaugeData — App Store submission, every answer

Everything the submission form asks for, filled in and within the real
character limits. Copy straight out of the code blocks.

Verified against the code on 2026-09-16: prices and trial against
`daemon/src/billing.rs`, scopes against `shopify.app.toml`, URLs by fetching
them.

---

## Branding

**App name** (30)
```
GaugeData
```

**Subtitle / what sets your app apart** (62)
```
Watch visitors live — put a page on sale before they leave.
```

**App icon** — `app-icon-1200.png` in the repo root. 1200 × 1200.

---

## Listing content

**App introduction** (100 max, two sentences)
```
See who's on your store now. Place a real discount in real-time, directly to the visitor.
```

**App details** (500 max — *not* 2000)
```
Most analytics apps hand you a dashboard and leave the work to you. GaugeData watches your store live and lets you act on what you see without leaving Shopify. Watch visitors move through your store as it happens, then put a real discount on the exact page someone is viewing, with a countdown, and take it down in one tap. Live Scout flags pages worth a look and handles routine SEO upkeep on its own. No customer names, emails, or IP addresses are ever stored.
```

**Features** (3–5 boxes, 80 each)
```
Watch visitors move through your store live — pages, searches, carts, checkouts
```
```
Put a real discount on the page a visitor is viewing — stop it in one tap
```
```
Live Scout flags pages worth a look and fills in missing SEO on its own
```
Two spares if it takes five:
```
Stop any discount in one tap, storewide or on one page
```
```
Page speed, live visitor count and checkout health on one screen
```

---

## Media

**Feature media** — YouTube link to `shopify_demo_169.mp4`. Public, so it earns
search traffic of its own. 16:9, logo intro and outro either side of the
screencast, which keeps it promotional rather than instructional the way the
feature-media guidance asks.

**Screenshots** — `~/Desktop/untitled folder/`, 1600 × 900, in this order.
Alt text is capped at 64.

| File | Shows | Alt text |
|---|---|---|
| `gd_appstore1.png` | Now screen | `Live page speed, visitor count and checkout health on one screen` |
| `gd_appstore2.png` | Live Activity | `Live feed of visitor page views, cart adds and recent orders` |
| `gd_appstore3.png` | Live Scout | `Live Scout SEO actions with toggles and a log of what it did` |
| `gd_appstore4.png` | Live Discount | `Live Discount form beside the banner running on the storefront` |

**YouTube description**
```
GaugeData shows what's happening on your Shopify store as it happens — who's browsing, what they're looking at, and whether checkout is going through.

In this demo, a discount is created inside the Shopify admin and goes live on the storefront seconds later, applied automatically at checkout. It comes back down in one tap.

https://gaugedata.app
```

---

## Category and discovery

- **Category:** Store management › Operations › Analytics
- **Secondary category:** leave blank. It's optional and invites extra scrutiny.

**Tags — Customer behavior**
Activity tracking · Broken links · Event tracking · Page views · Real-time tracking

Not session replay or visitor IP: the app records neither, and `read_advanced_dom_pixel_events` isn't requested.

**Tags — Marketing and sales**
Funnel analysis · Pixel tracking · Purchase tracking

Not abandoned cart (no recovery flow — the linger alert emails the *merchant*),
not UTM tracking (no UTM parsing anywhere in the code).

**Tags — Visuals and reports**
Analytics dashboard · Data export · Historical analysis

Not heat maps, not GDPR compliance — the app is compliant, it doesn't sell
compliance tooling to merchants.

**Search terms** (5, 20 each)
```
real-time analytics
```
```
live visitors
```
```
store analytics
```
```
live discount
```
```
flash sale
```

**Title tag** (54)
```
GaugeData — Real-Time Store Analytics & Live Discounts
```

**Meta description** (141)
```
See who's on your store right now — pages, searches, carts, checkouts — and put a real discount on the page they're viewing, live in seconds.
```

---

## Requirements and capabilities

- **App capabilities:** Embedded, Online Store. Nothing else.
- **My app requires:** Shopify Online Store. Not POS.
- **Testing account:** not needed.
- **External login:** none.
- **Protected customer data:** opt out. The order pixel reads only line-item
  titles, quantities and the total — never `checkout.email`, addresses or
  customer records. No `read_orders`, no `read_customers`.

**Languages:** all eight — English, German, French, Spanish, Italian, Dutch,
Brazilian Portuguese, Japanese. Every locale is complete against `en.ts`.
Portuguese is Brazilian (`planilha`, `tela`, `estoque`); don't also tick
Portugal, since `baseLang()` strips the region and serves both the same file.

---

## Links

| Field | Value | Checked |
|---|---|---|
| Privacy policy (required) | `https://api.gaugedata.app/privacy` | 200 |
| Developer website | `https://gaugedata.app` | 200 |
| Demo store | `https://gaugedata-dev.myshopify.com` | password page is bypassed for listing demo links |
| FAQ / Changelog / Tutorial / Docs | leave blank | those paths 404 |

---

## Contact

- **App submission email:** a Gmail read daily. Review correspondence lands
  here, and not answering it is grounds for suspension from submitting.
- **Merchant review email:** `support@gaugedata.app`
- **Support channel:** support email, `support@gaugedata.app`
- Add `noreply@shopify.com` to allowed senders, and confirm mail to
  `support@gaugedata.app` actually arrives.

---

## Pricing — Manual pricing (legacy)

Keep Manual Pricing. The app creates its own subscriptions through
`appSubscriptionCreate`; switching to Shopify App Pricing would discard the
billing flow that's verified working.

Every figure matches `PLANS` in `daemon/src/billing.rs`, and `TRIAL_DAYS = 3`
is genuinely passed to the mutation.

| Plan | Handle | Price | Trial | Included | Cap |
|---|---|---|---|---|---|
| Starter | `starter` | $19 / 30 days | 3 days | 1,000 | $50 |
| Growth | `growth` | $39 / 30 days | 3 days | 10,000 | $150 |
| Pro | `pro` | $79 / 30 days | 3 days | 50,000 | $400 |
| Starter yearly | `starter_annual` | $190 / year | 3 days | 12,000 | $600 |
| Growth yearly | `growth_annual` | $390 / year | 3 days | 120,000 | $1,800 |
| Pro yearly | `pro_annual` | $790 / year | 3 days | 600,000 | $4,800 |

Yearly is ten months' price — Shopify rejects a yearly charge at or above
twelve times the monthly one, and quota and cap scale by twelve so paying up
front is never the worse deal.

### Plan features (40 characters each)

These four go in **every** plan, unchanged:
```
Live visitor feed and page speed
```
```
Live Discount, storewide or one page
```
```
Live Scout findings and SEO upkeep
```
```
Checkout health and CSV export
```

Only the quota line differs:
```
1,000 cart & checkout events/mo
```
```
10,000 cart & checkout events/mo
```
```
50,000 cart & checkout events/mo
```
```
12,000 cart & checkout events/yr
```
```
120,000 cart & checkout events/yr
```
```
600,000 cart & checkout events/yr
```

---

## Screencast for the reviewer

A second video, and the opposite of the feature media: all screencast,
instructional, unlisted is fine. Uninstall from the dev store first —
`shop_is_ready` skips OAuth while a valid token exists, so without that you
get dropped into the app with no consent screen to film.

1. Install — `https://api.gaugedata.app/auth/install?shop=gaugedata-dev.myshopify.com`, approve the scopes
2. Onboarding modal — the two setup steps
3. Theme embed — open the theme editor, flip GaugeData on, save
4. Now screen — browse the storefront in another tab, come back, show the visit land in Live Activity
5. Live Scout — Review list and Actions toggles
6. Live Discount — create one, show the banner on the storefront, stop it in one tap
7. Pricing — open the tab, show the plans, don't subscribe

Step 4 is the one that matters: it proves the tracking works end to end, which
a reviewer can't otherwise verify.

---

## Before submitting

1. `BILLING_TEST_MODE=false` on the `gaugedata` Railway service (currently
   `true`, which is what made the billing test safe).
2. Cancel the test subscription on the dev store so it isn't left running.
3. Run the automated checks last — they expire after 30 days.
