# GaugeData — marketing notes

What Shopify permits when advertising the app, and what we already have to
advertise with. Rules pulled from shopify.dev on 2026-09-16.

---

## Using Shopify's brand in ads

**We're already authorized.** Part A §5.2 of the [Partner Program
Agreement](https://www.shopify.ca/partners/terms#part-a) grants Partners the
right to use the App Store Ad Badge — no separate written permission needed.
Everything else is governed by the [Trademark Usage
Guidelines](https://www.shopify.com/press/brand).

### The badge

The one sanctioned way to put Shopify's brand in our advertising. It reads
*"Find it on the Shopify App Store"* and comes in white-on-black (preferred)
and black-on-white.

Download: `https://shopify.dev/zip/shopify-app-store-badges.zip`

Never: crop it, stretch or squash it, rotate or tilt it, change its colours,
add a gradient, shadow or border, animate it, layer anything over it, put it
on a busy background, or place it over another logo.

Size: at least 30px tall, with clear space all round equal to half its height.
Nothing — type, imagery, graphics — inside that space. On a web page it must
link to our App Store listing.

### Naming, which is where the real risk is

The Partner Agreement prohibits misspellings and abbreviations of "Shopify",
and the app naming rules say not to lead with the platform's name. That
extends to ad copy and domains.

- Do: **GaugeData — real-time analytics for your store**, with the badge
  underneath doing the Shopify signalling.
- Don't: "Shopify Live Analytics", or any headline that reads like a Shopify
  product.
- Don't: `shopify-gaugedata.com`, `shopifyanalytics.app`, or anything with
  Shopify (or a near-miss of it) in the domain.

The principle: advertise **GaugeData**. Let the badge carry Shopify.

---

## Assets we already have

All of it cleared Shopify's own listing review, so it's safe to reuse.

| Asset | Where | Notes |
|---|---|---|
| Demo video | `~/Desktop/shopify_demo_169.mp4`, and public on YouTube | 16:9, logo intro and outro, shows a discount going live on the storefront |
| Reviewer walkthrough | `https://api.gaugedata.app/review` | Longer, all screencast, `noindex` — for reviewers, not ads |
| Screenshots ×4 | `~/Desktop/untitled folder/gd_appstore*.png` | 1600×900, captioned, our own UI throughout |
| Pricing page | `https://api.gaugedata.app/pricing` | Monthly/yearly toggle, figures read off `billing.rs` |
| Listing copy | `SUBMISSION_ANSWERS.md` | Introduction, details, features — already written to Shopify's constraints |

None of the screenshots contain Shopify's logo. The demo video shows the
admin chrome, which is unavoidable for an embedded app and is fine.

---

## Copy that's already been through review

Reusable more or less verbatim — it was written to avoid unverifiable claims
and comparisons, which is also what ad platforms prefer.

> See who's on your store now. Place a real discount in real-time, directly to
> the visitor.

> A hesitating visitor is gone in a minute, and a page that gets views but no
> sales can go unnoticed for weeks.

Angles worth testing, in rough order of how distinctive they are:

1. **The discount** — watching someone hesitate on a page and putting that page
   on sale before they leave. Nothing else does this, so it's the sharpest hook.
2. **Live visibility** — page speed, visitor count, checkout health, as it
   happens.
3. **Scout** — SEO upkeep that happens without being asked.

Avoid in ads, same as in the listing: statistics we can't substantiate,
comparisons to other apps, and anything implying a guaranteed outcome.

---

## Before spending money

- Ads can't run until the listing is live — there's no destination URL before
  approval.
- Point ads at the App Store listing, not at `gaugedata.app`. Merchants
  install from the listing, and it carries the reviews and the trust.
- Audience is Shopify merchants specifically, not ecommerce generally.
