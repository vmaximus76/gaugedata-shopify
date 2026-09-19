# GaugeData Standalone — Build Plan

> Written 2026-09-11. Describes GaugeData standalone on its own terms.
> Founder decisions 2026-09-11: email and SMS are out; "Flux" is retired and everything
> is GaugeData; no technical vocabulary anywhere in the product — see §4.
> The interface is the three-column shell in `asi_master_console_1.tsx` — the founder's
> own design, measured in §2. It is not a derivative of anything.

---

## 1. What this is

**One console for a store that has no platform team.**

The owner pastes one line on their site. From then on GaugeData watches what happens
there, works out what's wrong, and proposes fixes as cards the owner approves. It makes
the store legible to search engines, speaks to visitors on the owner's own pages, and
shows the live traffic while it does it.

The customer is the independent retailer on WooCommerce, Wix, Squarespace,
BigCommerce, or a custom cart built years ago and never revisited. No developer, no
budget, no app ecosystem, no one selling to them.

**The shape of the thing:** a three-column console (§2) where findings arrive as
attributed cards (§3), nothing acts without approval, and the live feed never leaves the
screen.

---

## 2. The shell

**Canonical source: [`standalone/reference/asi_master_console_1.tsx`](standalone/reference/asi_master_console_1.tsx)** (650 lines). This is the
layout, measured. Not a proposal, and not `ASI_GaugeData.tsx` — that was a substitute an
agent produced after losing this one.

### Structure

A fixed-height header over a three-column body. One boolean (`isDark = viewMode ===
'telemetry'`) themes the entire app.

```
┌─ header  h-16 ────────────────────────────────────────────────┐
│  320px (identity)  │   flex-1 (mode toggle)   │  320px (status)│
├────────────────────┼──────────────────────────┼────────────────┤
│  aside  w-[320px]  │  main  flex-1 min-w-0  ◑ │  aside w-[320px]│
│  navigation        │  workspace               │  context        │
└────────────────────┴──────────────────────────┴────────────────┘
```

**Both sides are 320px.** Not 260/360 — that asymmetry was corrected deliberately.

**The header segments match the columns beneath them.** Each header segment carries the
same width class and the same collapse transition as its column
(`w-[320px]` → `w-0 px-0 opacity-0`, `transition-all duration-300`), with a matching
border, so the vertical rules stay aligned through the animation. This is the detail
that makes the shell feel like one appliance rather than a header sitting on some panels.

**The collapse toggles live on the center column, not the sidebars.** Both are children
of `<main>`, absolutely positioned at `top-1/2 -translate-y-1/2` with `-left-3` and
`-right-3`, `w-6 h-6 rounded-full`, `z-50`. Anchoring them to the fluid center is why
they sit exactly on the borders at any width and follow the column as it grows.

**The floating lens does the arithmetic.** `fixed bottom-6`, and its right offset is
`right-[344px]` when the right column is open, `right-6` when collapsed — 320 + 24, so
it stays flush to the boundary either way. Collapsed it is `w-72 h-[120px]` showing the
last three events; expanded `w-[32rem] h-[24rem]` showing the full feed.

The lens is always present (§3 — the mode toggle is dropped), except when *Right now*
is open in the center, where the full feed already owns the screen.

### The three columns

**Mechanics here; contents in §3.**

- **Left (320px)** — navigation. Grouped items under `text-[10px] font-semibold
  uppercase tracking-widest` headings. Active item tints to its section color;
  `getThemeConfig()` carries that tint through the center workspace and the right column
  so the whole screen shifts together.
- **Center (fluid)** — the workspace for whatever is selected.
- **Right (320px)** — the Action Center, swapping to a live device preview while the
  owner is drafting. Phone frame with notch for phone-shaped previews, browser chrome
  for page-shaped ones, and it fills in as they type.

That preview is the strongest idea in the file: write on the left, watch the real thing
appear on the right. For an owner who has never set up a campaign, it removes the
learning curve entirely.

### Typography

`text-sm` navigation, `font-medium` at rest and `font-semibold` when active, `text-xs` /
`text-[10px]` for labels and metadata, `font-mono` only for timestamps. **No
`font-black` anywhere** — that was rejected explicitly, twice.

### The feed

Three columns: `Time` (w-20, mono) · `Event` (w-36/40, a colored badge) · `Details`
(fluid, truncating). Newest first — the array is appended to and reversed at render,
with no `scrollIntoView` anywhere. That was a deliberate fix: auto-scroll yanked the page
down every few seconds. **Do not reintroduce it.**

`translateEvent()` maps each code to a plain-language badge — `0x04` renders as
*Item Added to Cart*. §4 makes that the only rendering: keep the dictionary, drop the
raw code from the UI.

### What this file predates

Decisions landed after it was written, so it is the **layout** authority, not the content
authority. §3 governs what goes in the columns. In short: email and SMS are gone,
"Telemetry" is not a word this buyer uses, "Live AI Triggers" says AI, and the mode
toggle is dropped. The header already says GaugeData, which is right.

### Two real bugs to fix when porting

- `shadow-[0_10_40px_rgba(0,0,0,0.3)]` on the lens is missing a unit on the second
  value, so the shadow never renders. Should be `0_10px_40px`.
- The center workspace caps itself at `max-w-4xl` / `max-w-2xl` inside an already-fluid
  column. On a wide screen that recreates exactly the floating-in-whitespace problem the
  three-column shell was built to solve. Let the center fill its column.
- `logs` grows without bound. Cap it.

---

## 3. What's in it

This is the merge. Six prototypes over six months worked out different pieces of the
same product; nothing below is new invention, it's the accumulated design collected in
one place, minus what today's decisions removed.

### Where each piece came from

| Piece | Origin |
|---|---|
| Card stream as the delivery surface, source stamped on every card | `fluxengine.tsx` |
| Approve / Dismiss on every proposed action | `fluxengine.tsx`, kept in all four since |
| A permanent right-hand approval queue | FluXPush "Silo B" / Action Center |
| Owner view vs. visitor view of the same screen | `fluxengine.tsx` `isAdminMode` |
| Plain-language instruction bar | `fluxengine.tsx` + `asi_master_console` command bar |
| Three-column shell, collapsible sides, floating lens | `asi_master_console_1.tsx` |
| Live device preview that fills in as you type | `asi_master_console_1.tsx` |
| Saved plays that stay running ("Active Arsenal") | `asi_master_console_1.tsx` |
| Journeys — trigger, wait, branch, act | FluXPush |
| Polls and preference collection | FluXPush "Interactions" |
| Setup wizard + guided tour | FluXPush |
| Reasoning shown beside the result | Forefront |
| Findability engine, upkeep loop, audit trail | GaugeData Shopify (shipping) |

### The card

Every finding, suggestion, and alert is a card. One anatomy everywhere:

- **What was found**, in the owner's language
- **Where it came from** — the page, the visitor, the evidence. `fluxengine` put the
  source name *and domain* on every card and every later version dropped it. Put it back
- **Why**, when the reason isn't obvious — Forefront showed the reasoning beside the
  result, which is the same instinct
- **One action, one dismiss**
- **What happened after** — the card holds its acted-on state and says what it did

**Nothing acts on its own.** Cards propose; the owner decides. That has survived every
iteration since the first file and is not up for revision.

### Saved plays

The owner keeps a small set of ready-made offers — *20% off, 48 hours*, *free shipping
over $35* — written once and stored. Seeing someone worth nudging, they fire one in a
single click.

Founder directive, 2026-05-25: *"if they have a constant 20% discount for this and that
they can create one, and then just hit the button and add it... a spot where they can
create a few custom ones and store them."*

**This is what makes watching worth doing.** A live visitor is a thirty-second
opportunity. If acting means opening a form and composing copy, the moment is gone before
the message is written, and the feature becomes something people admire once and never
use. A stored play collapses that to one click on the card in front of them.

It also keeps the human in charge without slowing them down: the merchant wrote the
offer, set the discount, and chose when to fire it. Nothing was generated and nothing
went out unapproved — the approval just happened earlier, once, instead of every time.

Already built in `asi_master_console_1.tsx` as `customPlays` (title, description, the
action, a theme). Carry it over.

### The right column is the Action Center

FluXPush made this a permanent rail and its own docs were blunt about why:

> *Always check the Action Center first. Nothing proceeds until you click Approve.*

That's the default state of the right column: the queue of everything waiting on the
owner. It swaps to the live device preview while they're actively drafting, then goes
back. One rail, two jobs, never empty.

### Owner view / visitor view

`fluxengine` had a single switch flipping the same screen between *Admin Editing* and
*End User Preview*. Both later versions dropped it. **It matters more here than it did
there**, because this product's whole job happens on a site GaugeData doesn't own:

The console can run **on their own storefront**, not only at gaugedata.app — the same
pasted line can bring the whole panel up over their live shop, and take it away cleanly
when closed. The owner looks at **their own live storefront**, flips the switch, and sees
what a visitor sees — the message showing, the details GaugeData filled in, what search engines
can now read. Flip back and those elements become editable in place.

That is the most direct possible answer to *what is this thing actually doing to my
site*, for a customer whose deepest worry is exactly that.

### The left column

| Group | Items |
|---|---|
| | **Your store** — overview |
| **Getting found** | What's missing · Your product details · What we've sent to search |
| **On your site** | Messages · Questions for visitors · When this, do that |
| **Who's visiting** | Visitors · Right now |
| **Setup** | Connections · Your details · Plan & billing · Team |

Notes on the ones that changed:

- **"When this, do that"** is Journeys, renamed per §4. FluXPush built it across
  channels — trigger, wait block, yes/no branch, action. With one channel it's simpler
  but not thin: *visitor viewed this three times and didn't buy → show them this* is the
  core loop of the product, and it's how the owner gets leverage without watching.
**Messages and questions are composed, not coded.** `SiteFlow-Studio` already built the
machinery for this and it is vendored at
[`standalone/reference/siteflow-composer.tsx`](standalone/reference/siteflow-composer.tsx)
(the block renderer, the layer navigator, and the inspector controls — text, color,
toggle group, select) with its data model at
[`siteflow-types.ts`](standalone/reference/siteflow-types.ts).

Two reasons it fits rather than merely existing:

- **The owner designs the message and watches it render as they type**, which is the
  right column's device preview (§2) with a real editor behind it instead of a form.
- **A message is a small block tree** — exactly what the renderer already takes. The
  same structure the builder used for whole pages describes a banner or a question card
  without changes.

Take the renderer and the controls; leave the pages, folders, and site-structure model
behind. This is a composer for one small element, not a website builder.

- **"Questions for visitors"** is Interactions/Polls. Worth keeping because it costs
  nothing — the pasted line already renders on the page, so asking a visitor a question
  needs no new delivery mechanism. It's also the only way this product learns anything a
  visitor chose to tell it, as against what it observed.
- **"What we've sent to search"** is the audit trail. The Shopify build already keeps an
  append-only log of every action; surfacing it is what makes the product provable rather
  than merely trusted.
- **Connections** is read-only, and stays read-only (§6). It's how the catalogue gets
  read, not a write path.
- **A/B Testing and Form Builder are out.** Testing needs volume this buyer doesn't
  have, and collecting addresses is pointless without a way to send to them.

### The mode toggle: dropped

`asi_master_console` split the app into Telemetry and Marketing with a header toggle. The
founder has since said it isn't required, and with the sidebar carrying everything it
becomes a second navigation system competing with the first.

**Instead: the lens is always on.** The live feed lives permanently in the floating panel
(collapsed: last three events; expanded: the full feed), and *Right now* in the sidebar
opens it full-screen. One navigation system, and the live data never goes away — which
was the point of the toggle's best feature anyway.

### First run

FluXPush opened with a three-step wizard and a guided tour, and the Shopify build ships
both. Keep them:

1. **Who you are** — name, logo, the site's address
2. **Paste this line** — with a live check that says *we can see your site* the moment
   it lands
3. **Are you on Google yet?** — a button right in the setup panel, exactly as the
   Shopify build does it. One click opens the search that shows whether Google has their
   shop, and they see the answer with their own eyes. If nothing comes back, the same
   panel gives the steps for *their* cart to get on Search Console and submit the
   sitemap (§7). This sits at the very start, not buried in a settings page, because for
   an unindexed store it is the thing that has to happen before anything else matters
4. **Here's what we found** — the scan's results, immediately, as cards

Step three is the product proving itself inside the first two minutes. It's the same
thing the public scan does, which means it's already built by step 1 of §10.

---

## 3a. Who it's for

**A company installs GaugeData and runs it on its own store.** That's the product. One
account, their shop, their decisions — no service in the middle, nobody to call.

Everything in the interface assumes that person: it opens on *your* store, speaks to the
owner directly, and never asks who the site belongs to. A product designed around
managing someone else's business reads wrong to the person who owns the business, and
that person is the customer.

**Multi-site is off until switched on.** A single checkbox in settings — *I have more
than one shop* — and only then does a switcher appear. Until it is ticked the concept
does not exist anywhere in the interface: no switcher, no empty site list, no greyed-out
menu, nothing to navigate past or wonder about. The console is simply *your shop*.

That is stronger than collapsing the feature when it is unused. A hidden-but-present
control still costs the owner a moment of *what is that, do I need it* — and this is a
buyer who has been made to feel behind (§4). Absent costs them nothing.

Tick it and a switcher appears. Nothing else changes: same screens, same words, same
actions, one site at a time.

**The obvious case is one person with several of their own shops.** Five storefronts of
your own is not managing anyone — it is just having five shops, and the setting should
be worded that way. It also happens to be what a marketer with a few clients needs,
which is a live route to market; but she is using the same product the owner uses, not an
agency edition. If a decision ever has to break one way, it breaks toward the owner
running it themselves.

**What the several-sites case adds, and nothing more:**

- The setting itself, worded as *more than one shop* — never as *clients* or *accounts*
- A switcher that keeps you in the same place when you move between sites
- A site list answering one question: where is something waiting on me?
- The reports already in the product, over a date range they choose

No "clients", no seats, no agency tier, no reseller SKU. If those ever become necessary
they are a later decision made on evidence, not an assumption baked into the shape now.

### Deployment: hosted by default, installable if wanted

**Hosted.** GaugeData runs the engine; the store pastes one line. Nothing to install,
no server, no port to open. This is the default and what almost every store should use —
it is the only version a small shop can complete on their own (§7).

**Installed.** A company that wants the engine inside its own infrastructure can run it
there: a single binary, their hardware, their network, their data never leaving it. Same
application, same interface, different address.

That matters for larger companies with policies about where data lives, and it is the
original appliance idea intact. It should stay a genuine option rather than a separate
product — and it must never become the path a small shop is expected to take.

---

## 4. The language rule

**Nothing in this product uses a technical word, and it never says "AI."**

The reason, in the founder's own words (2026-05-22, four months before this plan):

> *"A lot of businesses are scared of the Silicon Valley pitch — they're not really
> thinking about the small business, or the mental transition they're going to have to
> make from the old-school internet to this new fast-paced data pulling."*

That is the whole positioning in one sentence, and it is sharper than "avoid jargon."
These owners are not confused, they are **wary**. They have been made to feel behind by
an industry that never built anything for them. Jargon isn't just unclear to them — it's
the sound of being sold to by people who don't take their business seriously.

So the rule is not simplification. It is respect.

Not a style preference — a decision about who this is for. The buyer is a person who
runs a shop. "Structured data," "schema," "JSON-LD," "telemetry," "metadata," "index,"
"crawler," "API," "AI-powered" — every one of these either means nothing to them or
means *something is going to happen to my store that I don't control*. Every competitor
is racing to stamp AI on the box. Not saying it means never having to explain it away.

**Name the helper, don't describe the machinery.** *Scout found 12 things on your site*
is plain, honest, claims nothing about how it works, and makes approve-before-acting feel
natural: a helper that asks first. Never "the AI suggests," never "our algorithm."

**Plain is not vague.** This is the trap, and it's the difference between a product and
a gimmick:

| No | Yes |
|---|---|
| "Your SEO score is 62" | "Three of your products don't say what they cost" |
| "Missing structured data" | "Search engines can see this page, but can't tell what's on it" |
| "Schema validation failed" | "The price on this page is written in a way search engines skip" |
| "AI-optimized metadata" | "We wrote a short description for this page. Want to use it?" |

Specific-and-plain is harder to write than either jargon or fluff. It is the product.

**Applies everywhere:** the interface, the scan report, the marketing site, the emails,
the support replies. If a sentence would make a florist reach for a search engine to
understand it, rewrite the sentence.

---

## 5. Where findability lives

The site being invisible to search is the thing this customer most needs fixed and least
knows about. It is not a feature hidden in a settings page — it is **the main channel**,
and with email and SMS gone (§8) it is the reason the second mode exists at all.

The framing that makes it explain itself:

> Email and texts reach people who already know you.
> **We reach the ones who don't.**

Stated that way, the owner understands what this does without hearing a single technical
word — and it's the honest description of the difference, not a simplification.

What the channel does:

- **Reads the site** the way a crawler does and reports what a search engine can and
  cannot determine from it — per page, in plain language. Not a score.
- **Generates the complete structured description** the site should have — the business,
  the site, every product with price, availability, images — and hosts it, always current.
- **Delivers it** through the line already pasted on the site, filling only what each
  page is missing.
- **Pushes changes out** to search engines the moment they happen, instead of waiting
  to be re-crawled.
- **Keeps watching.** Products change, links break, pages move. It re-supplies.

---

## 6. The two decisions everything follows from

### Access is earned, not demanded — and it unlocks the real product

Two levels, and the difference between them is most of the product's value.

**Level 1 — the pasted line alone. No credentials at all.**
The scan, the structured description, on-site messages, live visitor telemetry. Works in
the first minute, asks for nothing, and can't break anything. This is what a prospect and
a trial get, and it's why the front door stays a paste rather than a project.

**Level 2 — connected, with a key the merchant generates themselves.**
Once someone has signed up, asking them to create an API key in their own admin is an
ordinary request, not a deal-breaker — every integration their platform has ever had
works this way. WooCommerce generates scoped, revocable REST keys from the merchant's own
settings screen.

What connecting unlocks, none of which an overlay can do:

| Connected | Why the overlay can't |
|---|---|
| Write the description, alt text and title into the **actual product** | The fix then lives in their catalogue and survives with or without us |
| Create a **real coupon that applies at checkout** | An overlay can announce an offer; it can't make the till honour it |
| Read **live stock and price** | So we never publish a price that changed an hour ago |
| See **completed orders** | So "did the nudge work" has an answer |

**API keys are not database credentials.** A scoped platform key the merchant makes and
can revoke is routine. Direct MySQL/Postgres access is not, and stays out of scope (§7) —
most shared hosts refuse remote connections anyway, and it asks for far more than the job
needs.

**The daemon already does all of this.** The Shopify SKU holds a token, executes writes
through the platform's own API, creates real discounts, and records every action in an
append-only log. Connecting WooCommerce is the same shape against a different API — which
is exactly what a platform pack is for (§7).

**The progression is the sales path, not a compromise:** the scan sells, the line proves
it, the connection is what they're paying for.

### The front door is the scan, not the install

Type a URL, see what's wrong. No account, no payment, no code on the site.

- Demonstrates the problem before asking for anything, to someone who doesn't know they
  have it.
- Works on any site on the open web, so it's an outbound tool as much as an inbound one.
- Is sellable by hand before the rest of the product exists.

---

## 7. The hard part

**Reading a store's catalogue from a site you have no access to.** That is the entire
engineering risk; everything else is ordinary work.

Three approaches, best first, per site:

**The store already publishes it.** WooCommerce serves
`/wp-json/wc/store/v1/products` publicly and unauthenticated by design — it backs the
Cart and Checkout blocks. If that holds on real stores, the largest slice of this market
hands over a complete, correctly-typed catalogue for free.

**Verified 2026-09-11 — it works.** Tested against live stores
(`woocommerce.com`, `barefootbuttons.com`): HTTP 200, full catalogue JSON, no auth.
Every field the schema needs is present — `name`, `sku`, `permalink`, `prices`
(with `currency_code`), `is_in_stock`, `images[]`, `description`, `brands` — plus real
`average_rating` and `review_count`, so stores with genuine reviews can get stars
honestly.

**The trap:** `prices.price` is in *minor units*. `'195'` with `currency_minor_unit: 2`
is **$1.95, not $195**. Divide by 10^minor_unit. Getting this wrong publishes a price
100x off, which is exactly the failure this plan says is worse than having no schema at
all. Two lines of code, and a very easy bug to ship.

**The pages describe themselves partially.** Walk `sitemap.xml`, read what each product
page already exposes — OpenGraph, microdata, markup fragments, title and description.

**Nothing is structured.** Infer from the page. Lowest confidence, always shown to the
owner for confirmation before publishing. A wrong price in structured data is worse than
no structured data.

Crawl like a good citizen: honor `robots.txt`, rate-limit per host, identify honestly,
cache hard.

### Platform packs — know the cart, don't guess the site

The carts are a **finite list**. Roughly fifteen platforms cover nearly every non-Shopify
store: WooCommerce, Magento/Adobe Commerce, PrestaShop, OpenCart, BigCommerce, Wix,
Squarespace, Ecwid, Big Cartel, Zen Cart, osCommerce, X-Cart, Shift4Shop, Volusion,
Drupal Commerce.

So don't infer each site from nothing. **Detect the platform, then apply a mapping
already known to be correct.** Inference drops to being the fallback for genuine
one-offs instead of the main path.

**Step one is fingerprinting**, and it's cheap: `<meta name="generator">`, known paths
(`/wp-json/`, `/index.php?route=`, `/cart.php`), body classes, cookie names, asset path
shapes, JS globals. Usually one request.

**Each pack says how to read that platform**, in this order of preference — this order
matters:

1. **Platform API.** WooCommerce's public Store API, Ecwid's, BigCommerce's storefront
   JSON. Clean, typed, theme-proof
2. **Platform-standard markup.** What the platform emits regardless of theme — body
   classes, `itemprop`, Woo's own price wrapper
3. **Theme-agnostic signals.** OpenGraph, existing microdata, sitemap shape
4. **CSS selectors last.** WooCommerce has thousands of themes and the DOM differs across
   all of them. Selectors are the layer that breaks on a theme update, so they are the
   floor, not the foundation

A pack also records the shape of the site: product and collection URL patterns, sitemap
location, pagination, and currency conventions.

**Packs are data files, not code.** One per platform. Adding a cart is a file, not a
release — and when a platform changes, one file fixes it.

**Why this compounds:** when parity keeps failing on a platform, the pack is wrong, and
correcting it fixes **every store on that platform at once**. Per-site inference gives
you nothing back; a pack library gets permanently better with each store seen. That is
the difference between a crawler that has to work hard forever and an asset that
appreciates.

**Parity keeps it safe.** The pack proposes, the rendered page confirms. A wrong or stale
pack degrades to *ask the owner* rather than to publishing bad data — so packs can be
written optimistically without risking accuracy.

### Getting the schema right when there is none

Most of these stores have **no structured data at all** — nothing was ever added, because
nothing ever prompted them. That is the reason the product exists, and it is also the
riskiest case: with nothing already on the page, everything published is something
GaugeData inferred, with no existing markup to check itself against.

**A wrong price in structured data is worse than no structured data.** It can surface a
bad price in search results, and it is the merchant's name on it, not ours.

**The check that solves this is not a confidence model — it's parity.**

Before anything is published for a page, fetch the rendered page and confirm that each
value about to be declared actually appears on it. The price in the graph must be the
price a visitor reads. Same for title, availability, currency, image.

That single check does three jobs at once:

1. **Accuracy** — catches a bad read of the catalogue before it reaches a search engine
2. **Cloaking safety** — declaring data that isn't on the page is exactly what search
   engines penalize. Parity is the rule, so enforce it mechanically rather than trusting
   the extractor
3. **Confidence scoring** — anything that fails parity is what the owner gets asked
   about. No machine-learning tier needed: the page is the ground truth

Whatever fails becomes a card: *this page doesn't show a price anywhere we can find — is
it $49.99?* Owner confirms or corrects, and it publishes.

**What gets generated for a store with nothing:**

| Type | Notes |
|---|---|
| `Organization` | Name, URL, logo, social profiles |
| `WebSite` + `SearchAction` | Makes the site's own search usable from results |
| `Product` + `Offer` | The main event. `name`, `image`, `offers.price`, `priceCurrency`, `availability` are what rich results actually require |
| `BreadcrumbList` | Cheap, and clarifies site structure to a crawler |
| `ItemList` | Collection and category pages |

One `@graph` per page, and `@id` matching the canonical URL exactly — trailing slash
included — so entities resolve to one thing instead of fragmenting.

**Never generate `review` or `aggregateRating`.** They're tempting because they produce
stars in results, and inventing them is a manual-penalty offense. If the store has real
reviews, read them; if not, the field doesn't exist. This is the same line as §9.

Validate every generated graph against the Rich Results Test and the Schema.org
validator before it goes live, and keep the result — *this page passed, on this date* is
worth showing the owner.

### Are they even on Google yet?

Perfect structured data on a site Google has never indexed changes nothing. Checking
this is step one of the scan, not an afterthought — and in practice it splits the
customer base in two: some of these stores are indexed and merely illegible, others
aren't in the index at all.

**Three states, three different conversations:**

| State | What they need |
|---|---|
| Not indexed | Get found at all. Search Console + a sitemap, before schema matters |
| Indexed but illegible | The main case. Google sees pages, can't tell what's on them |
| Indexed and legible | Upkeep — keep it accurate as the catalogue changes |

**Don't scrape Google to find out.** Automated `site:` queries violate Google's terms
and get blocked. Do what the Shopify build already does: hand the owner a one-click link
to that search and let them look. Free, honest, and it's their own eyes on it —
more convincing than a number we assert.

**Search Console is theirs to set up, and we make it trivial.** Verification needs their
Google account; GaugeData has no credentials and never will (§6). What GaugeData can do
is remove every bit of friction around it:

- Say plainly why it matters — *this is how you find out whether Google can see your
  shop, and it's free*
- **Give the instructions for their actual cart.** This belongs in the platform pack:
  Wix and Squarespace have Search Console wired into their own settings; WordPress has a
  specific place for it; a custom cart needs the file or meta-tag method. "Settings →
  SEO → Verify" for the platform they're actually on beats a link to Google's generic
  documentation by a mile
- **Hand them their sitemap URL** — the pack knows where it is — so submitting it is
  paste-and-done
- Confirm afterwards, as a card: *your sitemap is submitted, Google has your pages*

**Optional, later:** with the owner's consent, a read-only Google connection would let
GaugeData show which pages are actually indexed and which aren't, inside the console.
That's a much smaller ask than database credentials and it's genuinely useful — but it
stays optional, and the product must work completely without it.

### Delivery: the pasted line, and one upgrade path

The pasted line is the default and always will be — it's what makes the install a paste
instead of a project.

Its one weakness (§9) is that injected JSON-LD needs the crawler to run JavaScript.
Google does; others are patchier. Two things already cover most of that gap: the hosted
graph is a real static URL that can be submitted directly, and changes are pushed to
search engines server-to-server.

**The third option, for stores that want it: edge injection.** If a site routes through
a CDN with edge compute, a worker can inject the schema into the HTML *in transit*, so
it's present in the raw response on the first crawl with no rendering step at all. It is
technically the best delivery there is.

The cost is that it needs the owner to point their DNS at the CDN — a much larger ask
than pasting a line, and for many of these owners a blocking one. So: an option for
those who can, never a requirement, and never the thing the product depends on.

**Direct database access is out of scope.** Connecting to a merchant's MySQL/Postgres to
read the catalogue would give the best data of all, and it breaks the rule the whole
product rests on (§6): no credentials, no access, nothing we can damage. It is also
impractical here — most shared hosts don't accept remote connections, and this owner
doesn't know their database login. It belongs to a different, larger buyer on a custom
cart with no API. Keep it out of this one.

---

## 8. Channels: decided

**Email and SMS are out.** Founder decision, 2026-09-11, and it makes the product
smaller in the right way.

Mailchimp, Klaviyo and the rest do email properly and this customer may already use one.
Competing there would mean sending infrastructure, deliverability, domain reputation,
list hygiene, CAN-SPAM — and for SMS, carrier registration, per-message cost, and TCPA,
where penalties are per-message and the plaintiff's bar is active. That is a second
business with its own legal surface.

**What this buys:** GaugeData needs **no sending infrastructure of any kind.** The one
pasted line is the entire delivery mechanism — it supplies the structured description to
search engines *and* renders anything shown on the site. Nothing leaves the customer's
own pages. That is a genuinely unusual position for a marketing product and it removes
an entire category of cost, risk, and support burden.

**What ships:**

| Channel | Status |
|---|---|
| **Getting found** | The main channel. The pasted line already carries it |
| **On-site messages** | The same line, rendering a message on the owner's own pages. No new infrastructure |
| **Browser notifications** | Later, if ever. Needs a permission flow and a service worker — real work, and a real annoyance to shoppers. Not v1 |
| ~~Email~~ · ~~SMS~~ | Out. Not a sidebar item, not "coming soon" |

Don't leave retired channels visible as greyed-out icons. An empty promise in a nav bar
is worse than a smaller, honest product.

## 9. The honest limits

State these in the product and in the sales conversation. This customer has been lied to
by SEO people before, and precision is the differentiator.

**A pasted line depends on the crawler running JavaScript.** Google does this reliably;
others less so. This is why the hosted description is a real, static, fetchable URL that
can be submitted directly, and why changes are pushed to engines server-to-server. The
overlay is one of three delivery paths, not the only one.

**Reading a catalogue from outside is imperfect.** Where GaugeData is inferring rather
than reading, the card says so and asks the owner to confirm.

**Findability is not traffic.** GaugeData makes a site describable. It does not promise
rankings and must never imply it. The claim is *search engines can now read your
products* — verifiable, and enough.

---

## 10. Build order

**1. The scan.** Public page: enter a URL, get the report as cards — each naming what it
found and where. One crawl, no account, nothing installed. This is the front door, the
outbound tool, the first thing that can earn money, and it proves the reading works
before anything is built on it.

**2. The shell.** Port the layout per §2 — 320/fluid/320, the segment-matched header,
the chevrons on the center borders, the offset-aware lens — with the contents from §3
and every label per §4. Build it against the scan's output so it has real cards in it from day one.

**3. The line and the description.** Snippet, site-key identity, hosted structured
description, delivery, IndexNow push, page-level fill. **Ship for one platform first** —
whichever the scan shows is most common and cleanest to read.

**4. Accounts and payment.** Sign-in, site keys, billing. **Flat price per site**: a store thinks in *my website*, one number, monthly. Value doesn't scale with their
traffic, so the price shouldn't either.

**5. Live telemetry.** Turn the monitor on with real events. The lens stops being a demo.

**6. On-site messages.** The second mode's other use of the same pasted line. No new
infrastructure.

**7. Coverage.** More platforms — Wix, Squarespace, BigCommerce, custom carts. Breadth
of sites, not breadth of channels.

---

## 11. Open questions

Only these are left, and all four are yours — nothing here is blocked on research.

| # | Question | Why it matters |
|---|---|---|
| 1 | **Price per site** | Flat monthly per site, one account holding many (§3a). The number is open. Whatever it is, it should not be $9.99 — same reasoning that moved the Shopify floor to $19. Note a marketer reselling needs room to mark it up |
| 2 | **Is the scan free or paid?** | It's the nearest-term revenue either way, but the answer changes what gets built around it: a free scan needs a signup path, a paid one needs checkout before results |
| 3 | **The sidebar labels** | Proposed in §3. They are the most-read words in the product and §4 makes them load-bearing, so they're yours to overrule |
| 4 | **Is the helper called Scout here?** | It exists in the Shopify build. A named helper is how §4 avoids saying "AI" — carry it over or pick another name |

**Closed 2026-09-11:**

- **WooCommerce catalogue check — passes.** Verified against live stores. Step 3 is an HTTP client, not a crawler, for the largest slice of the market (§7)
- **Which platform ships first — WooCommerce**, for the same reason
- **"Flux" and "ASI" both retired.** Everything is GaugeData — one name, for the standalone and the Shopify app alike. The `asi_` prefix survives only as a historical filename in `standalone/reference/`
- **The mode toggle — dropped.** One navigation system; the lens is always on (§3)
- **Email and SMS — out** (§8)
- **Raw hex layer — deleted.** Plain language only (§4)

---

## 12. Implementation footnote

*Operational note, not a design input.*

Some low-level machinery exists in the `gaugedata` repo and is platform-neutral: the
64-byte telemetry packet, the JSON-LD serializer, and the IndexNow client. Reuse of that
kind is just not writing the same serializer twice. It must never shape what this
product is or how it looks. Where sharing would constrain the design, fork the code and
keep the design.
