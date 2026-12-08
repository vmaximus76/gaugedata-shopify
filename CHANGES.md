# GaugeData billing fix — Shopify review requirement 1.2.2

Patch date: 2026-11-05 · Verified with `cargo check` (clean) and `cargo test` (154/154 pass).

## What was failing

The reviewer's screencast showed: merchant approves the subscription charge →
returns to the app → the Pricing page still shows "Start free trial" on every
plan. Three independent causes, all fixed here:

1. **No read path existed.** No daemon endpoint returned subscription state,
   so the dashboard *could not* display a subscribed state even when the
   webhook worked. The Pricing page was permanently "not subscribed".
2. **Webhook-only state sync, registered once, best-effort.** If the
   `app_subscriptions/update` registration failed at install (or a delivery
   was lost), an approved charge was never recorded. The code comment itself
   warned: "billing_status will silently never update."
3. **`BILLING_TEST_MODE` defaulted to `true` when unset** (config.rs), so a
   deployment without the env var explicitly set creates *test* charges in
   production — real merchants can never be billed.

## Files changed (replace these in your repo, same paths)

| File | Change |
|---|---|
| `daemon/src/billing.rs` | New `ACTIVE_SUBSCRIPTIONS_QUERY` + `reconcile_subscription_status()` (pulls live truth from `currentAppInstallation.activeSubscriptions` and syncs the local DB). New `GET /app/billing` handler (`handle_billing_status`). `handle_confirm` now reconciles on the approval-return landing (signature changed: takes `&Db` and `&ShopifyClient` now). `appSubscriptionCreate` now sends `replacementBehavior: APPLY_IMMEDIATELY` so plan switches replace the old subscription instead of double-billing. |
| `daemon/src/db.rs` | New `set_shop_billing_status()` (direct write/clear of `shops.billing_status` + `plan_name`) and `upsert_active_subscription()` (records a subscription found active on Shopify even with no local row; updates in place when the GID matches). |
| `daemon/src/config.rs` | `billing_test_mode` now defaults to **false** when `BILLING_TEST_MODE` is unset (was true). Doc comment updated. |
| `daemon/src/router.rs` | New route `GET /app/billing`. `handle_confirm` call site updated for the new signature. |
| `shopify.app.toml` | New `[[webhooks.subscriptions]]` block for `APP_SUBSCRIPTIONS_UPDATE`, so Shopify registers the webhook for **every** install at deploy time. The runtime registration in billing.rs remains as a fallback. |

## How the fix works

The billing state machine now has two paths instead of one:

- **Push (webhook):** unchanged — `app_subscriptions/update` → `sync_subscription_status`.
- **Pull (new, self-healing):** `reconcile_subscription_status()` queries
  Shopify's live API and makes the local DB match it:
  - active subscription found → subscription row upserted, `billing_status = 'active'`, plan recorded;
  - no active subscription → `billing_status` cleared (kills any stale state
    that survived an uninstall/reinstall — the "request approval again on
    reinstall" half of 1.2.2).

The pull path runs at exactly the two moments the merchant is looking at
billing: the confirmation-return landing (`/billing/confirm`) and every
dashboard billing-status request (`/app/billing`). A missed webhook can now
never leave an approved charge invisible for more than one page load.

## ⚠️ Action items for you

1. **Production env**: remove `BILLING_TEST_MODE` entirely (new default is
   false = real charges) or set `BILLING_TEST_MODE=false` on Railway.
   Test charges on development stores happen automatically, so review
   testing is unaffected.
2. **Deploy the TOML**: run `shopify app deploy` so the new webhook
   subscription reaches Shopify.
3. **Dashboard (separate repo — not in this patch)**: the Pricing page must
   call the new endpoint and render the subscribed state:

   ```
   GET {app_url}/app/billing
   Authorization: Bearer <App Bridge session token>
   ```

   Response:
   ```json
   {
     "status": "active",          // "active" | "none"
     "planKey": "starter",        // PLANS key, or null
     "planName": "Starter",       // display name, or null
     "testMode": false,
     "trialDays": 3
   }
   ```

   - `status: "active"` → show "You're on **{planName}**" (and keep the
     other plans visible for switching — the backend now replaces the old
     subscription safely).
   - `status: "none"` → current three "Start free trial" cards.
   - Refresh this call when the page regains focus, so returning from the
     Shopify approval screen shows the new state immediately.

4. **Retest the reviewer's exact flow**: fresh install → Pricing → Start
   free trial → Approve → return → Pricing page must show the active plan.

## What was already fine (no change needed)

HMAC verification, webhook idempotency/dedupe, usage-overage math, plan
definitions, the 3-day trial/grace alignment, `upsert_shop` clearing
`billing_status` on reinstall-after-uninstall, and the OAuth fixes from the
previous review round (2.3.2 / 2.3.4).
