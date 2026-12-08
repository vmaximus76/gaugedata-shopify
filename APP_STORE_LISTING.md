# GaugeData — App Store listing

Copy for the Shopify App Store page, plus exactly where each piece goes in the
Partner Dashboard and the image sizes to make.

Voice: plain language a non-technical merchant reads instantly. No "AI /
autonomous / telemetry / pipeline / engine" wording. "Scout" is the product
name for the always-on watcher. Search claims stay safe ("tells search engines
your data changed so they re-index"), nothing claims perfect checkout tracking.

---

## Where each piece goes

Partner Dashboard → **Apps** → GaugeData → **Distribution** → **Manage listing**
(or **App Store listing**). Fields, in order:

| Listing field | Use section below | Limit |
|---|---|---|
| App name | §1 | 30 characters |
| App icon | (make one) | 1200 × 1200 px, PNG, no rounded corners |
| App card subtitle | §2 | 62 characters |
| Primary category / subcategories | §7 | — |
| Feature media (the big image at the top) | §6 — **the demo video** | 16:9; video, or a 1600 × 900 px image |
| Screenshots (desktop) | §6, 4 of them | **1600 × 900 px** each, PNG or JPG |
| Mobile screenshots (optional) | not made | 900 × 1600 px |
| App introduction | §3 | 100 characters, two brief sentences |
| App details | §4 | **500 characters** (not 2000 — the form is strict) |
| Key benefits / feature list | §5 | 3–5 items, **80 characters each**, no empties |
| Demo store URL | `gaugedata-dev.myshopify.com` — the password page is bypassed for listing demo links, see §7 | — |
| Privacy policy URL | `https://api.gaugedata.app/privacy` | — |
| Pricing | set under **Pricing** (plans + 3-day trial come from the Billing API); add a one-line pricing summary in the listing | see §7 |
| Languages | §7 | — |
| Search terms | §7 | — |

**The assets that exist** (`~/Desktop/untitled folder/`) — the four screenshots
are 1600 × 900 px, the video is 16:9:

| File | Shows | Used as |
|---|---|---|
| `shopify_demo_169.mp4` | Logo intro → creating a discount → it appearing live on the storefront → logo outro | **Feature media** |
| `gd_appstore1.png` | Now screen — live gauges, Today tiles, Live Activity | Screenshot 1 |
| `gd_appstore2.png` | Live Activity feed, Recent Orders, This Week | Screenshot 2 |
| `gd_appstore3.png` | Live Scout — Review + Actions toggles + what Scout's done | Screenshot 3 |
| `gd_appstore4.png` | Live Discount form, with the storefront banner live beside it | Screenshot 4 |

The overlay copy already baked into each image is in §6. Order them 1–4 as above:
the Now screen reads best first, and the discount one lands last as the payoff,
matching the video.

---

## 1. App name

**GaugeData**

## 2. App card subtitle  (62 characters)

> Watch shoppers live — put a page on sale before they leave.  *(58)*

Alternates:
> Your store, live — and what to do about it.  *(43)*
> See your store live. Act on it without leaving Shopify.  *(54)*

---

## 3. App introduction  (100 characters, two brief sentences)

> See who's on your store pages, now. Place a discount in real-time to the visitor.  *(81)*

---

## 4. App details  (500 characters — hard limit)

The form gives you 500, not 2000. No links, no formatting, no statistics, no
testimonials — the field rejects the first two and reviewers reject the rest.

> If your store isn't on Google yet, people searching for what you sell can't find
> it, and a visitor who isn't sure can leave in a minute. GaugeData checks whether
> your store is in Google search and walks you through getting it listed. Scout can
> write missing product descriptions and image alt text, and it lets you know when a
> product page stops loading. You can also watch what visitors are looking at as they
> browse and put a discount on that page while they're still there, with a countdown.

*(494 characters; no statistics or data claims, per requirement 4.3)*

---

## 5. Features  (3–5 items, 80 characters each, no empty fields)

Describe what the merchant gets, never the mechanics behind it — Shopify calls
that out explicitly. Five is the maximum and worth using.

1. Check if your store is on Google, with steps to get it listed  *(61)*
2. Fill in missing product descriptions and image alt text  *(55)*
3. See what visitors view, search for and add to cart as it happens  *(64)*
4. Put a discount on one page or the whole store, and end it anytime  *(65)*
5. Find out when an add to cart or checkout fails, and why  *(55)*

---

## 6. What each asset says

This is the copy already on the finished images — recorded here so the alt text
and the listing body stay consistent with them, not as text still to be written.

**Feature media — `shopify_demo_169.mp4`**
Logo card reading *"create a real discount in real time"*, the discount being
made in the admin, the banner going live on the storefront, logo card to close.

**Screenshot 1 — `gd_appstore1.png` (Now)**
- Headline: **See your store performing in real-time. Visitor traffic with store journey, products browsed, and cart actions.**
- Live page speed, live visitor count, and live checkout health
- Displaying the last 15 minutes of activity, archiving the data when it is no longer live
- View store data for the week to discover patterns and adjust

**Screenshot 2 — `gd_appstore2.png` (Live Activity)**
- Headline: **Live activity feed shows visitor's path around the store. What they view, search, add to cart and order.**
- Spot what people actually want so you can feature it
- See where shoppers drop off and lose interest
- Follow one shopper's full path from landing to checkout

**Screenshot 3 — `gd_appstore3.png` (Live Scout)**
- Headline: **Scout watches your store around the clock and gives you a short list of actions worth making to help your store's performance.**
- Find the pages getting traffic but no sales and make adjustments
- Let Scout find and complete missing product and image data
- Keep every product listing complete and search-ready

**Screenshot 4 — `gd_appstore4.png` (Live Discount)**
- Headline: **Create and launch a discount for a certain product, category or store wide in seconds, directly to the visitors on your site in real-time.**
- Create a sale the moment traffic spikes on certain pages
- Close a hesitating shopper with an offer that's live before they leave
- Revoke the discount with one click and create a new one

**Alt text** — the listing form asks for it per image. Describe what the screen
shows, not the marketing line, e.g. *"GaugeData's Now screen showing live page
speed, visitor count, checkout success, and a feed of recent store activity."*

---

## 7. The rest of the form

- **Category:** Store management → Analytics. Subcategory: Marketing.
- **Pricing:** plans come from the Billing API — Starter $19 / Growth $39 /
  Pro $79 per 30 days, each with a **3-day free trial**. Listing pricing line:
  *"From $19/mo. 3-day free trial. Only cart & checkout events count toward
  your plan — page views are always free."* (Limits: 1,000 / 10,000 / 50,000
  cart & checkout events per 30 days. Say "cart and checkout events," never
  "visits.")
- **Languages:** list **all eight** — English, German, French, Spanish, Italian,
  Dutch, Portuguese, Japanese. Every locale is complete against `en.ts` as of
  2026-09-16, so the UI genuinely supports each one; Shopify's rule is to list
  the languages the UI supports. They're machine-translated and haven't been
  read by a native speaker, which is worth fixing eventually for German and
  Japanese but doesn't stop them being listed.
  Separately, an English listing set as primary is **auto-translated by Shopify**
  into Brazilian Portuguese, Danish, Dutch, French, German, Simplified Chinese,
  Spanish and Swedish — covering the subtitle, introduction, details, features,
  pricing, search terms and image alt text. That's the listing copy, not the
  app's UI; the two are separate things.
- **Search terms:** real-time analytics, live store activity, store speed,
  checkout monitoring, SEO, product SEO, live visitors, conversion.
- **Demo store:** `https://gaugedata-dev.myshopify.com`. The dev store's
  password page **is not a problem**: Shopify bypasses it for demo links
  clicked from a listing, and no store setting needs changing for that to
  work. (Dev store passwords can't be removed at all, so this is the only
  way it could work.) Link to the page that best shows the app off rather
  than the homepage, and add the contextual instructions the listing form
  asks for.
- **Every action is real.**
  - "Refresh product pages" writes a `gaugedata` metafield on each active
    product (`metafieldsSet`), bumping `updatedAt` so the sitemap re-crawls,
    and pings IndexNow.
  - "Live Discount" creates a real automatic or code discount
    (`discountAutomaticBasicCreate` / `discountCodeBasicCreate`,
    `write_discounts`), applied at checkout. A blank percentage sends only the
    banner. Sending a new one ends the previous discount first. "Stop"
    (`sale_end`) deletes the backing discount and drops the banner on demand.
  - Approving a Live Scout finding replays its action through the same
    execution path — approving actually does the thing.
  - "Live Scout Actions" (`daemon/src/scout.rs`) are opt-in, each off by
    default, run on the dashboard's ~11-minute poll on a background thread:
    fill blank meta descriptions on products and collections
    (`productUpdate` / `collectionUpdate`), fill blank image alt text
    (`productUpdateMedia`), and a once-a-day broken-link scan that GETs each
    active product's storefront URL and only reports. All `write_products`.
    Never a price or a discount. Turning a switch off stops that task.
- **Scopes:** `read_products, write_products, write_discounts, write_pixels,
  read_customer_events`. `write_pixels` + `read_customer_events` are for the
  order-tracking web pixel (`gaugedata-orders`) — no `read_orders`, so no
  Protected Customer Data gate.
- **Data:** event-level signals only (page path, event kind, device family,
  traffic source, a random per-browser id, page-load milliseconds). No names,
  emails, addresses, IPs, or order contents. `shop/redact` purges everything
  for a shop.
- **Install:** custom OAuth (`use_legacy_install_flow = true`) — the daemon
  runs its own code grant at `/auth/install` → `/auth/callback` so scopes can
  be granted before the dashboard (a static Vite build) ever loads. The
  callback lands the merchant in the embedded app.
- **Tokens:** expiring offline access tokens with refresh (Shopify's current
  requirement for new public apps).
