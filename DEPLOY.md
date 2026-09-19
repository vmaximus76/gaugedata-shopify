# Deploying GaugeData

Two Railway services in the `gaugedata` project (region `ams`), IaC in
`.railway/railway.ts`. Both build from a `Dockerfile` in their subdirectory.

| Service     | Root        | Public URL                                      | Notes                              |
|-------------|-------------|-------------------------------------------------|------------------------------------|
| `gaugedata` | `daemon/`   | `https://api.gaugedata.app`                      | Rust daemon. Custom domain (CNAME → Railway, DNS at Hostinger). Railway URL `gaugedata-production.up.railway.app` still resolves. Volume `/data` (SQLite), 500 MB, `ams`. |
| `dashboard` | `interface/`| `https://dash.gaugedata.app` | Vite build → nginx static. Custom domain on the `dashboard` service; the Railway URL `dashboard-production-9500.up.railway.app` still resolves but is no longer the app's front door. |

The daemon's `api.gaugedata.app` CNAME + `_railway-verify.api` TXT live in the
Hostinger DNS zone for `gaugedata.app` (which also hosts the marketing site —
leave `@`, `www`, `mail`, `MX`, `TXT`/SPF records alone).

## Shopify app record

- Distribution: **Public**. `client_id = d23a1b3dd2b4376e14272dd148ee6485`.
- **The distribution method is irreversible.** Never run `shopify app deploy`
  against an app whose distribution you haven't confirmed — a wrong pick
  there cannot be undone, and that is what forced the migration off the
  original app record.
- `use_legacy_install_flow = true` in `shopify.app.toml` is load-bearing:
  the daemon runs its own OAuth code grant (`daemon/src/oauth.rs`). Without
  the flag, `shopify app deploy` flips the app to Shopify-managed install,
  the daemon never gets a token, and every `/app/*` call 401s.
- New public apps only get **expiring** offline tokens (1 h access +
  90 d refresh). `daemon/src/token.rs` refreshes them; `daemon/src/oauth.rs`
  persists the pair on install. A non-expiring token from an older app is
  passed through untouched.

## Deploying a change

**Daemon or dashboard code:** `railway up --service <name> -e production`
from the repo root (`/Users/vmaximus/gaugedata`). Run it from the root —
`~/.railway/config.json` has had stale per-directory links before.

**Extensions or `shopify.app.toml`:** `shopify app deploy`. This is also the
only way the theme app extension (`gaugedata-tracker`), the "Send a special"
banner, and the order pixel (`gaugedata-orders`) reach a store.

**Scope changes** (the `[access_scopes] scopes` line): `shopify app deploy`
**and** update the daemon's `SHOPIFY_SCOPES` env var to match — the OAuth
install URL is built from the env var, not the TOML — **and** every existing
shop must reinstall (hit `/auth/install` again, click "Update") to grant the
new scope.

## Env vars

### `gaugedata` (daemon)

| Var                  | Value / purpose                                                        |
|----------------------|-----------------------------------------------------------------------|
| `SHOPIFY_API_KEY`    | App client ID (`d23a1b3d…`).                                          |
| `SHOPIFY_API_SECRET` | App client secret. Must match the Partner Dashboard exactly.          |
| `SHOPIFY_SCOPES`     | `read_products,write_products,write_discounts,write_pixels,read_customer_events` |
| `APP_URL`            | `https://api.gaugedata.app` — the daemon's own public URL. Builds the OAuth `redirect_uri` and webhook URLs; must match `redirect_urls` in `shopify.app.toml`. |
| `DASHBOARD_URL`      | Where the merchant lands after install (the dashboard service URL).   |
| `ADMIN_TOKEN`        | Bearer string gating `/admin/*`. Unset → those endpoints 404.         |
| `AI_API_KEY`         | OpenAI-compatible key for the insight engine.                         |
| `AI_BASE_URL`        | Defaults to `https://api.openai.com/v1`.                             |
| `AI_MODEL`           | Defaults to `gpt-4o-mini`.                                            |
| `BILLING_TEST_MODE`  | `true` on dev stores (no real charges). **Set `false` before App Store submission.** |
| `PORT`, `DB_PATH`    | `8080`, `/data/gaugedata.db`.                                         |

`AI_*` and `ADMIN_TOKEN` are set directly on the service, not in the IaC
`env` block.

### `dashboard`

| Var                    | Purpose                                        |
|------------------------|-----------------------------------------------|
| `VITE_SHOPIFY_API_KEY` | App client ID. Baked in at build time.        |
| `VITE_DAEMON_URL`      | The daemon's public URL. Baked in at build time — a change needs a full rebuild. |
| `DASHBOARD_URL`        | The dashboard's own URL.                       |

## Admin / diagnostic endpoints

All gated by `?token=<ADMIN_TOKEN>`, 404 on mismatch. Kept as operational tools.

- `GET /admin/diag?shop=<domain>` — runs one trivial Admin API call with the
  shop's stored token and returns Shopify's raw response or full error body,
  plus granted scopes and a masked token fingerprint. First stop for any
  "the daemon's Shopify calls are failing" report.
- `GET /admin/activate-pixel?shop=<domain>` — re-runs `webPixelCreate` for a
  shop, for turning the order pixel on without a full reinstall.
- `GET /admin/reset-shop?shop=<domain>` — deletes the shop row and everything
  cascading from it. A true clean slate for re-testing install.
- `GET /admin/waitlist` — the marketing-site waitlist signups.

## API version

`SHOPIFY_API_VERSION` in `daemon/src/shopify_client.rs` and `api_version`
in `shopify.app.toml` must stay in sync. Shopify retires a version ~1 year
after release; bump both when the current one nears sunset (currently
`2026-07`).

## Known follow-ups

- IndexNow submissions 422 against a password-protected dev store (the
  verifier can't fetch the key file). Re-check against a live merchant store.
- `main` is fast-forwarded to `feature/scout-control-plane` as of this doc.
