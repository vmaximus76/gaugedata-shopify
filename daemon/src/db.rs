use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::{Alert, AuditEntry, BillingSubscription, Event, Shop, StoreSettings};

/// A cloneable handle to the single SQLite connection backing the daemon.
/// SQLite serializes writers itself, so one connection behind a mutex is
/// enough at this scale -- no pooling until load testing (Phase 5) shows
/// contention.
/// A discount that is live right now.
///
/// `(id, coupon_id, code, headline, kind, amount, scope, ends_at, paths)`
pub type RunningOffer = (i64, Option<i64>, String, String, String, String, String, i64, String);

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        // SQLite disables foreign key enforcement by default per-connection;
        // this must be set every time a connection is opened, not just at
        // schema-creation time.
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        Self::migrate(&conn)?;
        // Additive column migrations for databases created before these
        // columns existed. SQLite has no "ADD COLUMN IF NOT EXISTS"; a
        // duplicate-column error just means it's already there.
        for stmt in [
            "ALTER TABLE events ADD COLUMN user_agent TEXT",
            // Tracks the real Shopify discount this offer created, so a
            // later "send a special" can end the previous discount instead
            // of letting two automatic discounts silently stack.
            "ALTER TABLE special_offers ADD COLUMN discount_gid TEXT",
            // NULL = storewide (banner on every page, discount on every
            // product). Set = scoped to one product or collection: the
            // banner only shows on that page, the discount only applies to
            // it -- for reacting to one specific page underperforming right
            // now rather than a storewide umbrella.
            "ALTER TABLE special_offers ADD COLUMN target_path TEXT",
            // 'automatic' (no code, applies instantly) or 'code' (shopper
            // enters it) -- which delete mutation to call when a later
            // special ends this one, and how the banner should read.
            "ALTER TABLE special_offers ADD COLUMN discount_kind TEXT",
            // Set only when discount_kind = 'code'. The banner shows this
            // prominently ("use code FLASH10").
            "ALTER TABLE special_offers ADD COLUMN discount_code TEXT",
            // One-time onboarding flag: once a merchant's dismissed the
            // Search Console setup prompt, it's done -- there's nothing to
            // revisit, so it drops out of the permanent UI rather than
            // sitting on a nav page nobody needs again.
            "ALTER TABLE store_settings ADD COLUMN search_console_onboarded INTEGER NOT NULL DEFAULT 0",
            // Expiring offline access tokens: Shopify no longer accepts
            // non-expiring tokens from new public apps on the Admin API, so
            // installs now yield a 1h token + a 90d refresh token. NULL in
            // all three = a legacy non-expiring token that needs no refresh.
            // Sites minted before accounts existed have no owner, and keep
            // working -- a shop that pasted the line should not stop
            // reporting because we added sign-up afterwards.
            "ALTER TABLE sites ADD COLUMN account_id INTEGER REFERENCES accounts(id) ON DELETE SET NULL",
            // Offers made before scoping existed cover the whole store, which
            // is what a NULL here means. CREATE TABLE IF NOT EXISTS does not
            // add a column to a table that is already there -- so without
            // this line, every deployment that already had site_offers would
            // answer "no such column: paths" on the discount page.
            "ALTER TABLE site_offers ADD COLUMN paths TEXT",
            "ALTER TABLE shops ADD COLUMN token_expires_at INTEGER",
            "ALTER TABLE shops ADD COLUMN refresh_token TEXT",
            "ALTER TABLE shops ADD COLUMN refresh_token_expires_at INTEGER",
            // Live Scout Actions: opt-in autonomous upkeep. Never touches
            // price or discounts -- only fills blank SEO/alt-text fields and
            // re-saves stale listings. Off by default like every other
            // autonomous flag.
            "ALTER TABLE store_settings ADD COLUMN autonomous_fill_seo INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE store_settings ADD COLUMN autonomous_fill_alt INTEGER NOT NULL DEFAULT 0",
            // Live Scout Review finders (produce findings, never act):
            // spike/surge alerts and the broken-link scan.
            "ALTER TABLE store_settings ADD COLUMN scout_watch_spikes INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE store_settings ADD COLUMN scout_check_links INTEGER NOT NULL DEFAULT 0",
        ] {
            match conn.execute(stmt, []) {
                Ok(_) => {}
                Err(rusqlite::Error::SqliteFailure(_, Some(msg)))
                    if msg.contains("duplicate column") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Db(Arc::new(Mutex::new(conn))))
    }

    fn migrate(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS shops (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                shop_domain     TEXT UNIQUE NOT NULL,
                access_token    TEXT NOT NULL,
                scopes          TEXT NOT NULL,
                tracking_token  TEXT UNIQUE NOT NULL,
                is_active       INTEGER NOT NULL DEFAULT 1,
                billing_status  TEXT,
                plan_name       TEXT,
                installed_at    INTEGER NOT NULL,
                uninstalled_at  INTEGER,
                updated_at      INTEGER NOT NULL,
                token_expires_at         INTEGER,
                refresh_token            TEXT,
                refresh_token_expires_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS events (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                shop_id         INTEGER NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
                payload         BLOB NOT NULL,
                checksum_valid  INTEGER NOT NULL,
                received_at     INTEGER NOT NULL,
                -- Captured at ingest so the activity feed can show device /
                -- browser instead of "someone did something". Nullable:
                -- pre-existing rows and header-less clients have none. We do
                -- not store the visitor's IP address (see PRIVACY_POLICY.md).
                user_agent      TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_events_shop_id ON events(shop_id);

            -- A standalone site: a shop on any cart, identified by a public
            -- key that travels in the one pasted line. Deliberately separate
            -- from `shops`, which carries Shopify's access token and domain
            -- rules -- a site has neither and never will.
            CREATE TABLE IF NOT EXISTS sites (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                domain      TEXT NOT NULL UNIQUE,
                site_key    TEXT NOT NULL UNIQUE,
                is_active   INTEGER NOT NULL DEFAULT 1,
                created_at  INTEGER NOT NULL
            );

            -- What happened on a site. Never who: no names, no email
            -- addresses, no IP addresses -- see PRIVACY_POLICY.md. `path` is
            -- the page, `kind` is what happened, and that is the whole of it.
            CREATE TABLE IF NOT EXISTS site_events (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                site_id     INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                visitor     TEXT NOT NULL,
                kind        TEXT NOT NULL,
                path        TEXT NOT NULL,
                title       TEXT,
                source      TEXT,
                device      TEXT,
                received_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_site_events_site ON site_events(site_id, received_at);

            -- The description we serve for a site, kept rather than rebuilt.
            -- The pasted line asks for this on every page load of every
            -- visitor, and building it means reading the shop's whole
            -- catalogue -- so building it per request would have us hammering
            -- a customer's own server once per pageview. It is built on a
            -- schedule instead, and served from here.
            -- A person who signed up. One row, one login. Sites hang off it.
            CREATE TABLE IF NOT EXISTS accounts (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                email         TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                created_at    INTEGER NOT NULL
            );

            -- A signed-in browser. Deliberately a separate row rather than a
            -- signed token: signing out, or being signed out, has to actually
            -- end the session rather than wait for it to expire.
            CREATE TABLE IF NOT EXISTS sessions (
                token      TEXT PRIMARY KEY,
                account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                expires_at INTEGER NOT NULL
            );

            -- What an account is paying, as Stripe last told us. Status is
            -- only ever written from a verified webhook, never from a
            -- browser coming back from checkout.
            CREATE TABLE IF NOT EXISTS subscriptions (
                account_id  INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
                stripe_id   TEXT,
                status      TEXT NOT NULL,
                sites       INTEGER NOT NULL DEFAULT 1,
                renews_at   INTEGER,
                updated_at  INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS site_graphs (
                site_id     INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                body        TEXT NOT NULL,
                products    INTEGER NOT NULL DEFAULT 0,
                built_at    INTEGER NOT NULL
            );

            -- A store that has given us keys of its own. The owner approves
            -- this on their own site and can revoke it there at any time;
            -- we never hold a password, only a key the store issued and the
            -- store can delete. One connection per site, replaced on
            -- reconnect rather than accumulated.
            -- What Scout is allowed to do on a store, and whether it must ask
            -- first. Stored per site, because it is the store owner's choice
            -- and has to survive the browser being closed -- these were a
            -- variable in a page before, which meant they did nothing at all.
            CREATE TABLE IF NOT EXISTS site_scout (
                site_id      INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                ask_first    INTEGER NOT NULL DEFAULT 0,
                fill_seo     INTEGER NOT NULL DEFAULT 1,
                fill_alt     INTEGER NOT NULL DEFAULT 1,
                fill_coll    INTEGER NOT NULL DEFAULT 1,
                scan_links   INTEGER NOT NULL DEFAULT 1,
                last_run_at  INTEGER
            );

            -- Everything Scout did, in the order it did it. Append-only: the
            -- owner has to be able to see exactly what was changed on their
            -- store and when, without taking our word for it.
            CREATE TABLE IF NOT EXISTS site_actions (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                site_id    INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                actor      TEXT NOT NULL,
                summary    TEXT NOT NULL,
                detail     TEXT,
                done_at    INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_site_actions ON site_actions(site_id, done_at);

            -- Things waiting on the owner: a broken link, a product Scout
            -- can't fix by itself, a change it wants approving. Cleared when
            -- acted on rather than deleted on sight, so the log stays honest.
            CREATE TABLE IF NOT EXISTS site_reviews (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                site_id    INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                kind       TEXT NOT NULL,
                headline   TEXT NOT NULL,
                detail     TEXT,
                ref        TEXT,
                state      TEXT NOT NULL DEFAULT 'open',
                found_at   INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_site_reviews ON site_reviews(site_id, state, found_at);

            -- A discount the store is running. One live at a time per site:
            -- two competing banners on one page is a mess, and two coupons a
            -- shopper could stack is a refund waiting to happen.
            --
            -- `coupon_id` is WooCommerce's own id, kept so stopping it can
            -- delete the real coupon rather than just hide the banner.
            CREATE TABLE IF NOT EXISTS site_offers (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                site_id     INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                coupon_id   INTEGER,
                code        TEXT NOT NULL,
                headline    TEXT NOT NULL,
                kind        TEXT NOT NULL,
                amount      TEXT NOT NULL,
                scope       TEXT NOT NULL DEFAULT 'all',
                -- The pages the bar is allowed to appear on, resolved when
                -- the offer is made. Empty means the whole store. Held here
                -- rather than worked out per page view: the tracker must not
                -- have to ask the store anything.
                paths       TEXT,
                started_at  INTEGER NOT NULL,
                ends_at     INTEGER NOT NULL,
                stopped_at  INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_site_offers ON site_offers(site_id, stopped_at, ends_at);

            -- Findings the owner has put away. Kept per site and per finding
            -- id, so "we can't add reviews you haven't been given" stops
            -- being said every time someone opens the page. Nothing is
            -- deleted: the finding is still true, it just isn't shouted.
            CREATE TABLE IF NOT EXISTS site_dismissed (
                site_id    INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                finding    TEXT NOT NULL,
                at         INTEGER NOT NULL,
                PRIMARY KEY (site_id, finding)
            );

            CREATE TABLE IF NOT EXISTS site_connections (
                site_id         INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                platform        TEXT NOT NULL,
                consumer_key    TEXT NOT NULL,
                consumer_secret TEXT NOT NULL,
                permissions     TEXT,
                connected_at    INTEGER NOT NULL
            );

            -- Shopify's expiring offline tokens: the access token lives in
            -- site_connections and dies, the refresh token lives here and is
            -- the thing that keeps the store usable past the first hour.
            -- One-time links that let someone who forgot their password
            -- choose a new one. Short-lived, single-use, worthless to anyone
            -- who isn't reading that email.
            CREATE TABLE IF NOT EXISTS account_resets (
                token      TEXT PRIMARY KEY,
                account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                expires_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS site_tokens (
                site_id       INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                refresh_token TEXT NOT NULL,
                expires_at    INTEGER NOT NULL
            );

            -- Real-time alerts: a shopper parked on a product page. One per
            -- visitor per page per day -- the point is a nudge, not a drip.
            CREATE TABLE IF NOT EXISTS site_alerts (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                site_id    INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
                visitor    TEXT NOT NULL,
                path       TEXT NOT NULL,
                day        INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                emailed    INTEGER NOT NULL DEFAULT 0
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_site_alerts_dedupe
                ON site_alerts(site_id, visitor, path, day);

            -- The IndexNow key a standalone store publishes at its own root,
            -- so search engines will believe us when we say "re-crawl this".
            CREATE TABLE IF NOT EXISTS site_indexnow (
                site_id   INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                key_value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS site_prefs (
                site_id         INTEGER PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
                email_lingering INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS billing_subscriptions (
                id                          INTEGER PRIMARY KEY AUTOINCREMENT,
                shop_id                     INTEGER NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
                shopify_subscription_gid    TEXT UNIQUE,
                usage_line_item_gid         TEXT,
                plan_key                    TEXT NOT NULL,
                status                      TEXT NOT NULL,
                capped_amount_cents         INTEGER NOT NULL,
                usage_balance_cents         INTEGER NOT NULL DEFAULT 0,
                reported_event_count        INTEGER NOT NULL DEFAULT 0,
                created_at                  INTEGER NOT NULL,
                updated_at                  INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_billing_subscriptions_shop_id ON billing_subscriptions(shop_id);

            CREATE TABLE IF NOT EXISTS webhook_log (
                id                    INTEGER PRIMARY KEY AUTOINCREMENT,
                shopify_webhook_id    TEXT UNIQUE NOT NULL,
                shop_domain           TEXT NOT NULL,
                topic                 TEXT NOT NULL,
                payload_json          TEXT NOT NULL,
                received_at           INTEGER NOT NULL,
                processed_at          INTEGER,
                status                TEXT NOT NULL
            );

            -- Permission Registry: one row per shop holding the merchant's
            -- opt-in toggles for autonomous action. Absent row == all
            -- defaults (everything false, Scout Mode). See control.rs.
            CREATE TABLE IF NOT EXISTS store_settings (
                shop_id                     INTEGER PRIMARY KEY REFERENCES shops(id) ON DELETE CASCADE,
                autonomous_price_change     INTEGER NOT NULL DEFAULT 0,
                autonomous_sale_push        INTEGER NOT NULL DEFAULT 0,
                autonomous_seo_update       INTEGER NOT NULL DEFAULT 0,
                autonomous_fill_seo         INTEGER NOT NULL DEFAULT 0,
                autonomous_fill_alt         INTEGER NOT NULL DEFAULT 0,
                scout_watch_spikes          INTEGER NOT NULL DEFAULT 1,
                scout_check_links           INTEGER NOT NULL DEFAULT 0,
                scout_mode_only             INTEGER NOT NULL DEFAULT 1,
                search_console_onboarded    INTEGER NOT NULL DEFAULT 0,
                updated_at                  INTEGER NOT NULL DEFAULT 0,
                updated_by                  TEXT
            );

            -- "Send a special" ("sale_push"): one live offer per shop, shown
            -- as a storefront banner by the tracker extension while
            -- unexpired. A new send overwrites the old one -- there's only
            -- ever one thing "in front of shoppers" at a time.
            CREATE TABLE IF NOT EXISTS special_offers (
                shop_id         INTEGER PRIMARY KEY REFERENCES shops(id) ON DELETE CASCADE,
                headline        TEXT NOT NULL,
                discount_text   TEXT NOT NULL DEFAULT '',
                created_at      INTEGER NOT NULL,
                expires_at      INTEGER NOT NULL,
                discount_gid    TEXT,
                target_path     TEXT,
                discount_kind   TEXT,
                discount_code   TEXT
            );

            -- IndexNow ownership key, one per shop, generated on first use
            -- and never rotated -- Bing/Yandex/etc. verify a submission by
            -- fetching this exact key back from the shop's own domain (via
            -- the app proxy), so it has to stay stable.
            CREATE TABLE IF NOT EXISTS indexnow_keys (
                shop_id     INTEGER PRIMARY KEY REFERENCES shops(id) ON DELETE CASCADE,
                key_value   TEXT NOT NULL
            );

            -- id -> title cache for the live feed. Populated opportunistically
            -- from the products/update webhook (see product_sync.rs); a
            -- cart-add event only ever carries a bare variant id, and there's
            -- no public storefront endpoint to resolve that to a name.
            CREATE TABLE IF NOT EXISTS product_titles (
                shop_id     INTEGER NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
                variant_id  INTEGER NOT NULL,
                title       TEXT NOT NULL,
                updated_at  INTEGER NOT NULL,
                PRIMARY KEY (shop_id, variant_id)
            );

            -- Scout feed: AI-suggested actions with an approve/dismiss
            -- lifecycle. recommended_action_json is the payload the Act
            -- panel would dispatch on approval.
            CREATE TABLE IF NOT EXISTS ai_alerts (
                id                      INTEGER PRIMARY KEY AUTOINCREMENT,
                shop_id                 INTEGER NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
                session_id              TEXT,
                severity                TEXT NOT NULL DEFAULT 'medium',
                alert_type              TEXT NOT NULL,
                title                   TEXT NOT NULL,
                detail                  TEXT NOT NULL,
                recommended_action_json TEXT NOT NULL,
                status                  TEXT NOT NULL DEFAULT 'pending',
                dedupe_key              TEXT,
                created_at              INTEGER NOT NULL,
                resolved_by             TEXT,
                resolved_at             INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_ai_alerts_shop_status ON ai_alerts(shop_id, status);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_ai_alerts_dedupe
                ON ai_alerts(shop_id, dedupe_key) WHERE dedupe_key IS NOT NULL AND status = 'pending';

            -- Append-only audit trail: every AI/human decision. Never updated,
            -- never deleted (except by shop cascade on redact).
            CREATE TABLE IF NOT EXISTS audit_log (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                shop_id         INTEGER NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
                session_id      TEXT,
                actor           TEXT NOT NULL,
                action          TEXT NOT NULL,
                reason          TEXT,
                payload_json    TEXT,
                created_at      INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_audit_log_shop ON audit_log(shop_id, id DESC);
            "#,
        )
    }

    pub fn find_shop_by_tracking_token(&self, token: &str) -> rusqlite::Result<Option<Shop>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_domain, access_token, scopes, tracking_token, is_active, \
             billing_status, plan_name, installed_at, uninstalled_at, updated_at, \
             token_expires_at, refresh_token, refresh_token_expires_at \
             FROM shops WHERE tracking_token = ?1",
            params![token],
            row_to_shop,
        )
        .optional()
    }

    pub fn find_shop_by_domain(&self, domain: &str) -> rusqlite::Result<Option<Shop>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_domain, access_token, scopes, tracking_token, is_active, \
             billing_status, plan_name, installed_at, uninstalled_at, updated_at, \
             token_expires_at, refresh_token, refresh_token_expires_at \
             FROM shops WHERE shop_domain = ?1",
            params![domain],
            row_to_shop,
        )
        .optional()
    }

    /// Picks any one active shop, for tooling that needs a shop to act
    /// against but wasn't told which one (e.g. simulate_traffic.rs run
    /// without `--shop`). Not meant for anything request-serving --
    /// "some shop" is only a sensible answer to give a local dev script.
    pub fn first_active_shop(&self) -> rusqlite::Result<Option<Shop>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_domain, access_token, scopes, tracking_token, is_active, \
             billing_status, plan_name, installed_at, uninstalled_at, updated_at, \
             token_expires_at, refresh_token, refresh_token_expires_at \
             FROM shops WHERE is_active = 1 ORDER BY id LIMIT 1",
            [],
            row_to_shop,
        )
        .optional()
    }

    /// Creates the shop on first install, or refreshes its access token/scopes
    /// on re-install/re-auth. The `tracking_token` (the storefront-facing,
    /// write-only secret) is generated once and kept stable across re-installs.
    /// Token expiry metadata is written separately by the caller via
    /// `update_shop_tokens` when the OAuth response carried it.
    // ---------------------------------------------------------------- sites

    /// Find or create a site by domain, returning its public key.
    ///
    /// The key is public by design -- it travels in a script tag on a page
    /// anyone can view, so it is an identifier, not a secret. It says *which
    /// shop is reporting*, never *who may read the shop's data*.
    pub fn upsert_site(&self, domain: &str, now: i64) -> rusqlite::Result<(i64, String)> {
        let conn = self.0.lock().unwrap();

        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT id, site_key FROM sites WHERE domain = ?1",
                params![domain],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        if let Some(found) = existing {
            return Ok(found);
        }

        let key: String = (0..24)
            .map(|_| {
                const A: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
                A[(rand::random::<usize>()) % A.len()] as char
            })
            .collect();

        conn.execute(
            "INSERT INTO sites (domain, site_key, created_at) VALUES (?1, ?2, ?3)",
            params![domain, key, now],
        )?;
        Ok((conn.last_insert_rowid(), key))
    }

    /// Resolve the key a page reported with. Returns nothing for an unknown
    /// or switched-off key, so ingest simply stops rather than erroring at a
    /// shopper's browser.
    pub fn site_by_key(&self, key: &str) -> rusqlite::Result<Option<(i64, String)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, domain FROM sites WHERE site_key = ?1 AND is_active = 1",
            params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    }

    /// Has this shop's line ever reported? The honest test of whether the
    /// install actually happened -- a shop can say it pasted the line, but
    /// only the line itself can prove it.
    pub fn site_has_reported(&self, site_id: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM site_events WHERE site_id = ?1)",
            params![site_id],
            |r| r.get::<_, i64>(0).map(|n| n == 1),
        )
    }

    pub fn insert_site_event(
        &self,
        site_id: i64,
        visitor: &str,
        kind: &str,
        path: &str,
        title: Option<&str>,
        source: Option<&str>,
        device: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_events (site_id, visitor, kind, path, title, source, device, received_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![site_id, visitor, kind, path, title, source, device, now],
        )?;
        Ok(())
    }

    /// The raw event rows for a site, newest first. What actually happened,
    /// one line each -- the feed behind "everything as it happens".
    pub fn site_feed(
        &self,
        site_id: i64,
        limit: i64,
    ) -> rusqlite::Result<Vec<(String, String, String, String, Option<String>, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            // Heartbeats keep the live timer honest; they are not news.
            // Left in, they bury every real page view and basket under a
            // page saying it is still open.
            "SELECT visitor, kind, path, COALESCE(title, path), device, received_at \
             FROM site_events WHERE site_id = ?1 AND kind <> 'here' \
             ORDER BY received_at DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![site_id, limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Everyone seen in the last `window_ms`, newest activity first, one row
    /// per visitor with where they are now and how long they have been there.
    pub fn live_visitors(
        &self,
        site_id: i64,
        since: i64,
    ) -> rusqlite::Result<Vec<(String, String, String, Option<String>, Option<String>, i64, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            // Only the first event of a visit carries where they came from;
            // the heartbeats that follow leave it null. A bare GROUP BY would
            // pick an arbitrary row and usually lose it, so take MAX() --
            // which skips nulls and keeps the one value that was set.
            "SELECT visitor, path, COALESCE(title, path) AS title, \
                    MAX(source) AS source, MAX(device) AS device, \
                    MIN(received_at) AS first_seen, MAX(received_at) AS last_seen \
             FROM site_events \
             WHERE site_id = ?1 AND received_at >= ?2 \
             GROUP BY visitor \
             ORDER BY last_seen DESC LIMIT 50",
        )?;
        let rows = stmt
            .query_map(params![site_id, since], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Today's totals for one site: visits, people, carts.
    ///
    /// Counted from the events themselves rather than kept as a running
    /// tally, so a number on screen is always what actually happened and
    /// can't drift away from the rows behind it.
    pub fn site_today(&self, site_id: i64, since: i64) -> rusqlite::Result<(i64, i64, i64)> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT \
               COUNT(*) FILTER (WHERE kind = 'view'), \
               COUNT(DISTINCT visitor), \
               COUNT(*) FILTER (WHERE kind = 'cart') \
             FROM site_events WHERE site_id = ?1 AND received_at >= ?2",
            params![site_id, since],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    }

    /// Page views per day for the last `days` days, oldest first.
    ///
    /// One row per day whether or not anything happened, so a quiet Tuesday
    /// is a zero in the line rather than a gap that makes the shape lie.
    pub fn site_daily(&self, site_id: i64, since: i64, day_ms: i64, days: usize) -> rusqlite::Result<Vec<i64>> {
        let conn = self.0.lock().unwrap();
        let mut out = Vec::with_capacity(days);
        let mut stmt = conn.prepare(
            "SELECT COUNT(*) FROM site_events \
             WHERE site_id = ?1 AND kind = 'view' AND received_at >= ?2 AND received_at < ?3",
        )?;
        for i in 0..days as i64 {
            let from = since + i * day_ms;
            out.push(stmt.query_row(params![site_id, from, from + day_ms], |r| r.get(0))?);
        }
        Ok(out)
    }

    /// The description we hold for a site, and when it was built.
    pub fn site_graph(&self, site_id: i64) -> rusqlite::Result<Option<(String, i64, i64)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT body, products, built_at FROM site_graphs WHERE site_id = ?1",
            params![site_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    }

    pub fn put_site_graph(
        &self,
        site_id: i64,
        body: &str,
        products: i64,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_graphs (site_id, body, products, built_at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(site_id) DO UPDATE SET body = ?2, products = ?3, built_at = ?4",
            params![site_id, body, products, now],
        )?;
        Ok(())
    }

    /// Sites whose description is older than `before`, oldest first, so the
    /// refresher always works on the stalest shop rather than the same one.
    // -------------------------------------------------------------- offers

    /// The offer a store is running, if any. Expired ones are not running:
    /// the banner has to stop on time whether or not anyone pressed stop.
    ///
    /// `(id, coupon_id, code, headline, kind, amount, scope, ends_at, paths)`

    /// Every offer a store is running, newest first. Expired ones are not
    /// running: a banner has to stop on time whether or not anyone pressed
    /// stop.
    ///
    /// A store may run several at once -- a sale on one category and another
    /// on a single product are two different announcements, and forcing them
    /// to take turns meant stopping one to start the other.
    pub fn running_offers(&self, site_id: i64, now: i64) -> rusqlite::Result<Vec<RunningOffer>> {
        let conn = self.0.lock().unwrap();
        let mut q = conn.prepare(
            "SELECT id, coupon_id, code, headline, kind, amount, scope, ends_at, IFNULL(paths,'') \
             FROM site_offers \
             WHERE site_id = ?1 AND stopped_at IS NULL AND ends_at > ?2 \
             ORDER BY started_at DESC",
        )?;
        let rows = q.query_map(params![site_id, now], |r| {
            Ok((
                r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?,
                r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?,
            ))
        })?;
        rows.collect()
    }

    /// The most recently started offer, when only one is wanted.
    pub fn running_offer(&self, site_id: i64, now: i64) -> rusqlite::Result<Option<RunningOffer>> {
        Ok(self.running_offers(site_id, now)?.into_iter().next())
    }

    /// One offer by id, whether or not it is the newest -- stopping names
    /// which one to stop now that several may be running.
    pub fn running_offer_by_id(
        &self,
        site_id: i64,
        offer_id: i64,
        now: i64,
    ) -> rusqlite::Result<Option<RunningOffer>> {
        Ok(self
            .running_offers(site_id, now)?
            .into_iter()
            .find(|o| o.0 == offer_id))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_offer(
        &self,
        site_id: i64,
        coupon_id: Option<i64>,
        code: &str,
        headline: &str,
        kind: &str,
        amount: &str,
        scope: &str,
        paths: &str,
        now: i64,
        ends_at: i64,
    ) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_offers \
             (site_id, coupon_id, code, headline, kind, amount, scope, paths, started_at, ends_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![site_id, coupon_id, code, headline, kind, amount, scope, paths, now, ends_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn stop_offer(&self, site_id: i64, offer_id: i64, now: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        let n = conn.execute(
            "UPDATE site_offers SET stopped_at = ?1 \
             WHERE id = ?2 AND site_id = ?3 AND stopped_at IS NULL",
            params![now, offer_id, site_id],
        )?;
        Ok(n > 0)
    }

    /// Put a finding away, or bring it back.
    pub fn set_dismissed(&self, site_id: i64, finding: &str, away: bool, now: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        if away {
            conn.execute(
                "INSERT OR REPLACE INTO site_dismissed (site_id, finding, at) VALUES (?1, ?2, ?3)",
                params![site_id, finding, now],
            )?;
        } else {
            conn.execute(
                "DELETE FROM site_dismissed WHERE site_id = ?1 AND finding = ?2",
                params![site_id, finding],
            )?;
        }
        Ok(())
    }

    pub fn dismissed(&self, site_id: i64) -> rusqlite::Result<Vec<String>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare("SELECT finding FROM site_dismissed WHERE site_id = ?1")?;
        let rows = stmt
            .query_map(params![site_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    // --------------------------------------------------------------- scout

    /// What Scout may do on a store. Absent means the defaults, which is
    /// everything on and nothing gated -- the same as the Shopify side.
    pub fn scout_settings(&self, site_id: i64) -> rusqlite::Result<(bool, bool, bool, bool, bool)> {
        let conn = self.0.lock().unwrap();
        let row = conn
            .query_row(
                "SELECT ask_first, fill_seo, fill_alt, fill_coll, scan_links \
                 FROM site_scout WHERE site_id = ?1",
                params![site_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)? != 0,
                        r.get::<_, i64>(1)? != 0,
                        r.get::<_, i64>(2)? != 0,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, i64>(4)? != 0,
                    ))
                },
            )
            .optional()?;
        Ok(row.unwrap_or((false, true, true, true, true)))
    }

    /// Set one switch by name. Unknown names are refused rather than ignored,
    /// so a typo in the console can't silently do nothing.
    pub fn set_scout_setting(&self, site_id: i64, name: &str, on: bool) -> rusqlite::Result<bool> {
        let column = match name {
            "ask_first" => "ask_first",
            "fill_seo" => "fill_seo",
            "fill_alt" => "fill_alt",
            "fill_coll" => "fill_coll",
            "scan_links" => "scan_links",
            _ => return Ok(false),
        };
        let conn = self.0.lock().unwrap();
        conn.execute(
            &format!(
                "INSERT INTO site_scout (site_id, {column}) VALUES (?1, ?2) \
                 ON CONFLICT(site_id) DO UPDATE SET {column} = ?2"
            ),
            params![site_id, if on { 1 } else { 0 }],
        )?;
        Ok(true)
    }

    pub fn log_action(
        &self,
        site_id: i64,
        actor: &str,
        summary: &str,
        detail: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_actions (site_id, actor, summary, detail, done_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![site_id, actor, summary, detail, now],
        )?;
        Ok(())
    }

    /// `(actor, summary, detail, done_at)`, newest first.
    pub fn recent_actions(
        &self,
        site_id: i64,
        limit: i64,
    ) -> rusqlite::Result<Vec<(String, String, Option<String>, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT actor, summary, detail, done_at FROM site_actions \
             WHERE site_id = ?1 ORDER BY done_at DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![site_id, limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Record something needing the owner, once. The same problem found again
    /// tomorrow must not become a second row shouting the same thing.
    pub fn add_review(
        &self,
        site_id: i64,
        kind: &str,
        headline: &str,
        detail: Option<&str>,
        reference: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        let already: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM site_reviews \
             WHERE site_id = ?1 AND kind = ?2 AND IFNULL(ref,'') = IFNULL(?3,'') AND state = 'open')",
            params![site_id, kind, reference],
            |r| r.get(0),
        )?;
        if already {
            return Ok(());
        }
        conn.execute(
            "INSERT INTO site_reviews (site_id, kind, headline, detail, ref, found_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![site_id, kind, headline, detail, reference, now],
        )?;
        Ok(())
    }

    /// `(id, kind, headline, detail, ref, found_at)` -- only what is still open.
    pub fn open_reviews(
        &self,
        site_id: i64,
    ) -> rusqlite::Result<Vec<(i64, String, String, Option<String>, Option<String>, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, kind, headline, detail, ref, found_at FROM site_reviews \
             WHERE site_id = ?1 AND state = 'open' ORDER BY found_at DESC LIMIT 50",
        )?;
        let rows = stmt
            .query_map(params![site_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Close one, with what was decided. Scoped to the site so an id from
    /// somewhere else cannot touch it.
    pub fn close_review(&self, site_id: i64, review_id: i64, state: &str) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        let n = conn.execute(
            "UPDATE site_reviews SET state = ?1 WHERE id = ?2 AND site_id = ?3 AND state = 'open'",
            params![state, review_id, site_id],
        )?;
        Ok(n > 0)
    }

    // ---------------------------------------------------------- connections

    /// Store the keys a store just issued us. Replaces any previous pair --
    /// reconnecting must not leave an old key behind that still works.
    pub fn put_site_connection(
        &self,
        site_id: i64,
        platform: &str,
        consumer_key: &str,
        consumer_secret: &str,
        permissions: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_connections \
             (site_id, platform, consumer_key, consumer_secret, permissions, connected_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(site_id) DO UPDATE SET \
             platform = ?2, consumer_key = ?3, consumer_secret = ?4, permissions = ?5, connected_at = ?6",
            params![site_id, platform, consumer_key, consumer_secret, permissions, now],
        )?;
        Ok(())
    }

    /// `(platform, consumer_key, consumer_secret, permissions, connected_at)`
    pub fn site_connection(
        &self,
        site_id: i64,
    ) -> rusqlite::Result<Option<(String, String, String, Option<String>, i64)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT platform, consumer_key, consumer_secret, permissions, connected_at \
             FROM site_connections WHERE site_id = ?1",
            params![site_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
    }

    /// Forget the keys. The owner still has to revoke them on their own site
    /// for them to stop working, which is what the console tells them.
    pub fn delete_site_connection(&self, site_id: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute("DELETE FROM site_connections WHERE site_id = ?1", params![site_id])?;
        conn.execute("DELETE FROM site_tokens WHERE site_id = ?1", params![site_id])?;
        Ok(())
    }

    /// The refresh token and access-token expiry for a site's Shopify
    /// connection, if it has one. Manual-token connections have neither.
    pub fn put_site_token(&self, site_id: i64, refresh_token: &str, expires_at: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_tokens (site_id, refresh_token, expires_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(site_id) DO UPDATE SET refresh_token = ?2, expires_at = ?3",
            params![site_id, refresh_token, expires_at],
        )?;
        Ok(())
    }

    /// `(refresh_token, expires_at)`
    pub fn site_token(&self, site_id: i64) -> rusqlite::Result<Option<(String, i64)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT refresh_token, expires_at FROM site_tokens WHERE site_id = ?1",
            params![site_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    }

    /// Insert a linger alert unless one already fired today for this
    /// visitor on this page. Returns the new id, or None when deduped.
    pub fn insert_site_alert(
        &self,
        site_id: i64,
        visitor: &str,
        path: &str,
        day: i64,
        now: i64,
    ) -> rusqlite::Result<Option<i64>> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO site_alerts (site_id, visitor, path, day, created_at)              VALUES (?1, ?2, ?3, ?4, ?5)",
            params![site_id, visitor, path, day, now],
        )?;
        if conn.changes() == 0 {
            return Ok(None);
        }
        Ok(Some(conn.last_insert_rowid()))
    }

    /// Alerts newer than `after`, oldest first -- what the console poll asks for.
    pub fn site_alerts_since(
        &self,
        site_id: i64,
        after: i64,
    ) -> rusqlite::Result<Vec<(i64, String, String, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, path, visitor, created_at FROM site_alerts              WHERE site_id = ?1 AND id > ?2 ORDER BY id ASC LIMIT 20",
        )?;
        let rows = stmt
            .query_map(params![site_id, after], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Did this site get an alert email recently? The rate limit that keeps
    /// a busy store from turning into a mailing list.
    pub fn emailed_alert_within(&self, site_id: i64, ms: i64, now: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM site_alerts              WHERE site_id = ?1 AND emailed = 1 AND created_at > ?2)",
            params![site_id, now - ms],
            |r| r.get::<_, i64>(0),
        )
        .map(|e| e != 0)
    }

    pub fn mark_alert_emailed(&self, id: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute("UPDATE site_alerts SET emailed = 1 WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Whether linger alerts should also arrive by email. On by default.
    pub fn email_lingering(&self, site_id: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        match conn.query_row(
            "SELECT email_lingering FROM site_prefs WHERE site_id = ?1",
            params![site_id],
            |r| r.get::<_, i64>(0),
        ) {
            Ok(v) => Ok(v != 0),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(true),
            Err(e) => Err(e),
        }
    }

    pub fn set_email_lingering(&self, site_id: i64, on: bool) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_prefs (site_id, email_lingering) VALUES (?1, ?2)              ON CONFLICT(site_id) DO UPDATE SET email_lingering = ?2",
            params![site_id, on as i64],
        )?;
        Ok(())
    }

    /// Each visitor's most recent act: `(visitor, path, kind, at)`. This is
    /// what "who is lingering" reads -- someone whose newest event is an
    /// aging page view and whose older events are all behind it.
    pub fn site_events_last_per_visitor(
        &self,
        site_id: i64,
    ) -> rusqlite::Result<Vec<(String, String, String, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT visitor, path, kind, MAX(received_at) FROM site_events              WHERE site_id = ?1 GROUP BY visitor LIMIT 500",
        )?;
        let rows = stmt
            .query_map(params![site_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// When this visitor last opened this page. Pairs with the
    /// still-here heartbeat: a visitor parked on a product keeps saying
    /// "here", and this says how long they've been saying it.
    pub fn site_event_last_view(
        &self,
        site_id: i64,
        visitor: &str,
        path: &str,
    ) -> rusqlite::Result<Option<i64>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT MAX(received_at) FROM site_events \
             WHERE site_id = ?1 AND visitor = ?2 AND path = ?3 AND kind = 'view'",
            params![site_id, visitor, path],
            |r| r.get(0),
        )
        .optional()
        .map(|v| v.flatten())
    }

    /// The store's IndexNow key: created once, kept forever, published by
    /// the owner as a one-line file at their own root.
    pub fn site_indexnow_key(&self, site_id: i64) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT key_value FROM site_indexnow WHERE site_id = ?1",
            params![site_id],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn put_site_indexnow_key(&self, site_id: i64, key_value: &str) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO site_indexnow (site_id, key_value) VALUES (?1, ?2) \
             ON CONFLICT(site_id) DO UPDATE SET key_value = ?2",
            params![site_id, key_value],
        )?;
        Ok(())
    }

    /// The page title a visitor's alert belongs to, so a notification can
    /// say "Jacket" instead of "products/jacket".
    pub fn site_event_title(
        &self,
        site_id: i64,
        visitor: &str,
        path: &str,
    ) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT title FROM site_events \
             WHERE site_id = ?1 AND visitor = ?2 AND path = ?3 AND title IS NOT NULL \
             ORDER BY received_at DESC LIMIT 1",
            params![site_id, visitor, path],
            |r| r.get(0),
        )
        .optional()
        .map(|v| v.flatten())
    }

    /// The site's public key, by id -- the half of the credential that
    /// platform script injections have to carry in their URL.
    pub fn site_key_of(&self, site_id: i64) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT site_key FROM sites WHERE id = ?1",
            params![site_id],
            |r| r.get(0),
        )
        .optional()
    }

    /// The site's own public address, by id.
    pub fn site_domain_of(&self, site_id: i64) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT domain FROM sites WHERE id = ?1",
            params![site_id],
            |r| r.get(0),
        )
        .optional()
    }

    /// Swap in a refreshed access token without touching anything else.
    pub fn update_site_connection_secret(&self, site_id: i64, consumer_secret: &str) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE site_connections SET consumer_secret = ?2 WHERE site_id = ?1",
            params![site_id, consumer_secret],
        )?;
        Ok(())
    }

    pub fn sites_needing_refresh(&self, before: i64, limit: i64) -> rusqlite::Result<Vec<(i64, String)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.domain FROM sites s \
             LEFT JOIN site_graphs g ON g.site_id = s.id \
             WHERE s.is_active = 1 AND (g.built_at IS NULL OR g.built_at < ?1) \
             ORDER BY COALESCE(g.built_at, 0) ASC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![before, limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ------------------------------------------------------------- accounts

    pub fn create_account(&self, email: &str, hash: &str, now: i64) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO accounts (email, password_hash, created_at) VALUES (?1, ?2, ?3)",
            params![email, hash, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn set_password(&self, account_id: i64, hash: &str) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE accounts SET password_hash = ?1 WHERE id = ?2",
            params![hash, account_id],
        )?;
        Ok(())
    }

    /// A password-reset token. Single-use: deleted the moment it is spent,
    /// and worthless after its hour is up even if it never is.
    pub fn create_reset_token(&self, token: &str, account_id: i64, expires_at: i64) -> rusqlite::Result<()> {
        self.0.lock().unwrap()
            .execute("INSERT INTO account_resets (token, account_id, expires_at) VALUES (?1, ?2, ?3)",
                     params![token, account_id, expires_at])
            .map(|_| ())
    }

    /// Whose a token is, if it is live. Spent (deleted) tokens answer None,
    /// so a link can never be used twice.
    pub fn account_for_reset(&self, token: &str, now: i64) -> rusqlite::Result<Option<i64>> {
        self.0.lock().unwrap()
            .query_row(
                "SELECT account_id FROM account_resets WHERE token = ?1 AND expires_at > ?2",
                params![token, now],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn delete_reset_token(&self, token: &str) -> rusqlite::Result<()> {
        self.0.lock().unwrap()
            .execute("DELETE FROM account_resets WHERE token = ?1", params![token])
            .map(|_| ())
    }

    pub fn email_for_account(&self, account_id: i64) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT email FROM accounts WHERE id = ?1",
            params![account_id],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn account_by_email(&self, email: &str) -> rusqlite::Result<Option<(i64, String)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, password_hash FROM accounts WHERE email = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    }

    pub fn create_session(&self, token: &str, account_id: i64, expires_at: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO sessions (token, account_id, expires_at) VALUES (?1, ?2, ?3)",
            params![token, account_id, expires_at],
        )?;
        Ok(())
    }

    /// Resolve a session, and clear out anything expired while we're here so
    /// the table doesn't grow forever on its own.
    pub fn account_for_session(&self, token: &str, now: i64) -> rusqlite::Result<Option<(i64, String)>> {
        let conn = self.0.lock().unwrap();
        let _ = conn.execute("DELETE FROM sessions WHERE expires_at < ?1", params![now]);
        conn.query_row(
            "SELECT a.id, a.email FROM sessions s JOIN accounts a ON a.id = s.account_id \
             WHERE s.token = ?1 AND s.expires_at >= ?2",
            params![token, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    }

    /// Remove a store and everything held about it.
    ///
    /// Named table by table rather than left to cascade: SQLite only enforces
    /// foreign keys when asked to, and a delete that quietly leaves a store's
    /// visits behind is worse than one that fails loudly. Every table holding
    /// a `site_id` is listed here, so adding one without adding it here shows
    /// up as an orphan rather than never showing up at all.
    ///
    /// The store itself is untouched. This is our copy going away.
    pub fn delete_site_everything(&self, site_id: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        for table in [
            "site_events",
            "site_graphs",
            "site_scout",
            "site_actions",
            "site_reviews",
            "site_offers",
            "site_dismissed",
            "site_connections",
        ] {
            conn.execute(&format!("DELETE FROM {table} WHERE site_id = ?1"), params![site_id])?;
        }
        conn.execute("DELETE FROM sites WHERE id = ?1", params![site_id])?;
        Ok(())
    }

    /// The ids of every store on an account -- used to take them all away at
    /// once. The name-and-key version of this is `sites_for_account`.
    pub fn site_ids_for_account(&self, account_id: i64) -> rusqlite::Result<Vec<i64>> {
        let conn = self.0.lock().unwrap();
        let mut q = conn.prepare("SELECT id FROM sites WHERE account_id = ?1")?;
        let rows = q.query_map(params![account_id], |r| r.get(0))?;
        rows.collect()
    }

    /// The account, its stores, its sessions and what it was paying for.
    ///
    /// Irreversible by design: this is what "delete everything" has to mean
    /// or it should not say it.
    pub fn delete_account_everything(&self, account_id: i64) -> rusqlite::Result<()> {
        for site_id in self.site_ids_for_account(account_id)? {
            self.delete_site_everything(site_id)?;
        }
        let conn = self.0.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE account_id = ?1", params![account_id])?;
        conn.execute("DELETE FROM subscriptions WHERE account_id = ?1", params![account_id])?;
        conn.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
        Ok(())
    }

    pub fn delete_session(&self, token: &str) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE token = ?1", params![token])?;
        Ok(())
    }

    pub fn sites_for_account(&self, account_id: i64) -> rusqlite::Result<Vec<(String, String)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT domain, site_key FROM sites WHERE account_id = ?1 AND is_active = 1 ORDER BY domain",
        )?;
        let rows = stmt
            .query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Attach a site to whoever is signed in. An unowned site can be claimed;
    /// one that already has an owner never changes hands here.
    /// Who owns a site, if anyone has claimed it.
    pub fn site_account(&self, site_id: i64) -> rusqlite::Result<Option<i64>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT account_id FROM sites WHERE id = ?1",
            params![site_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .map(Option::flatten)
    }

    /// Take a store for this account when nobody is really holding it.
    ///
    /// Claims an unowned store, and also one whose owner has **never had a
    /// subscription at all** -- an account that never paid isn't being served,
    /// so it shouldn't be able to sit on a domain somebody is paying for.
    ///
    /// Deliberately narrow: "never had one" is not the same as "had one and
    /// stopped". A customer whose plan lapsed keeps their store, cancelled
    /// row and all, so nobody can take a domain off them while they sort out
    /// a card. Only accounts with no subscription row whatsoever let go.
    pub fn claim_unheld_site(&self, site_id: i64, account_id: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        let changed = conn.execute(
            "UPDATE sites SET account_id = ?1 WHERE id = ?2 AND ( \
                account_id IS NULL \
                OR account_id NOT IN (SELECT account_id FROM subscriptions) \
             )",
            params![account_id, site_id],
        )?;
        Ok(changed > 0)
    }

    pub fn claim_site(&self, site_id: i64, account_id: i64) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        let changed = conn.execute(
            "UPDATE sites SET account_id = ?1 WHERE id = ?2 AND account_id IS NULL",
            params![account_id, site_id],
        )?;
        Ok(changed > 0)
    }

    // --------------------------------------------------------- subscription

    /// `(status, renews_at, sites allowed)`
    pub fn subscription(
        &self,
        account_id: i64,
    ) -> rusqlite::Result<Option<(String, Option<i64>, i64)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT status, renews_at, sites FROM subscriptions WHERE account_id = ?1",
            params![account_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    }

    /// `sites` is how many stores the plan allows -- 1 on the single-store
    /// plan, more on the multi-store one. Passed as `None` when an event
    /// doesn't say (an invoice, say), and then the existing allowance is
    /// kept rather than quietly downgrading someone mid-subscription.
    pub fn set_subscription(
        &self,
        account_id: i64,
        stripe_id: Option<&str>,
        status: &str,
        renews_at: Option<i64>,
        sites: Option<i64>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO subscriptions (account_id, stripe_id, status, renews_at, sites, updated_at) \
             VALUES (?1, ?2, ?3, ?4, COALESCE(?5, 1), ?6) \
             ON CONFLICT(account_id) DO UPDATE SET \
               stripe_id = COALESCE(?2, stripe_id), status = ?3, renews_at = ?4, \
               sites = COALESCE(?5, sites), updated_at = ?6",
            params![account_id, stripe_id, status, renews_at, sites, now],
        )?;
        Ok(())
    }

    /// The account behind a Stripe customer, for webhooks arriving with only
    /// Stripe's own identifiers.
    pub fn account_by_stripe(&self, stripe_id: &str) -> rusqlite::Result<Option<i64>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT account_id FROM subscriptions WHERE stripe_id = ?1",
            params![stripe_id],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn upsert_shop(
        &self,
        domain: &str,
        access_token: &str,
        scopes: &str,
        now: i64,
    ) -> rusqlite::Result<Shop> {
        let conn = self.0.lock().unwrap();

        let existing: Option<(i64, bool)> = conn
            .query_row(
                "SELECT id, is_active FROM shops WHERE shop_domain = ?1",
                params![domain],
                |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0)),
            )
            .optional()?;

        match existing {
            Some((id, was_active)) => {
                // A shop that was inactive (uninstalled) is starting over,
                // not merely refreshing a token -- the free grace period
                // must restart with it. Otherwise a merchant who uninstalls
                // and reinstalls (which is exactly what Shopify's own app
                // reviewers routinely do) comes back to an app that looks
                // connected but silently drops every event, with no way to
                // tell why. A still-active shop re-authorizing (e.g. a scope
                // update) keeps its original install date.
                if was_active {
                    conn.execute(
                        "UPDATE shops SET access_token = ?1, scopes = ?2, is_active = 1, \
                         uninstalled_at = NULL, updated_at = ?3, token_expires_at = NULL, \
                         refresh_token = NULL, refresh_token_expires_at = NULL WHERE id = ?4",
                        params![access_token, scopes, now, id],
                    )?;
                } else {
                    conn.execute(
                        "UPDATE shops SET access_token = ?1, scopes = ?2, is_active = 1, \
                         uninstalled_at = NULL, updated_at = ?3, token_expires_at = NULL, \
                         refresh_token = NULL, refresh_token_expires_at = NULL, \
                         installed_at = ?3, billing_status = NULL WHERE id = ?4",
                        params![access_token, scopes, now, id],
                    )?;
                    // Onboarding has to run again. Uninstalling strips the
                    // theme app embed, so a returning merchant genuinely does
                    // need walking through switching it back on -- and without
                    // this they are dropped into a Now screen that stays empty
                    // with nothing telling them why. Their Scout preferences
                    // are left alone; those are choices, not first-run state.
                    conn.execute(
                        "UPDATE store_settings SET search_console_onboarded = 0 WHERE shop_id = ?1",
                        params![id],
                    )?;
                }
            }
            None => {
                let tracking_token = crate::oauth::generate_random_token(16);
                conn.execute(
                    "INSERT INTO shops \
                     (shop_domain, access_token, scopes, tracking_token, is_active, installed_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5)",
                    params![domain, access_token, scopes, tracking_token, now],
                )?;
            }
        }

        drop(conn);
        self.find_shop_by_domain(domain)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    /// Persists a freshly-refreshed token pair. Called after exchanging a
    /// `refresh_token` for a new expiring access token, without going
    /// through OAuth again.
    pub fn update_shop_tokens(
        &self,
        shop_id: i64,
        access_token: &str,
        token_expires_at: i64,
        refresh_token: &str,
        refresh_token_expires_at: i64,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE shops SET access_token = ?1, token_expires_at = ?2, refresh_token = ?3, \
             refresh_token_expires_at = ?4, updated_at = ?5 WHERE id = ?6",
            params![access_token, token_expires_at, refresh_token, refresh_token_expires_at, now, shop_id],
        )?;
        Ok(())
    }

    pub fn find_shop_by_id(&self, shop_id: i64) -> rusqlite::Result<Option<Shop>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_domain, access_token, scopes, tracking_token, is_active, \
             billing_status, plan_name, installed_at, uninstalled_at, updated_at, \
             token_expires_at, refresh_token, refresh_token_expires_at \
             FROM shops WHERE id = ?1",
            params![shop_id],
            row_to_shop,
        )
        .optional()
    }

    pub fn insert_event(
        &self,
        shop_id: i64,
        payload: &[u8],
        checksum_valid: bool,
        received_at: i64,
    ) -> rusqlite::Result<i64> {
        self.insert_event_with_context(shop_id, payload, checksum_valid, received_at, None)
    }

    pub fn insert_event_with_context(
        &self,
        shop_id: i64,
        payload: &[u8],
        checksum_valid: bool,
        received_at: i64,
        user_agent: Option<&str>,
    ) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO events (shop_id, payload, checksum_valid, received_at, user_agent) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                shop_id,
                payload,
                checksum_valid as i64,
                received_at,
                user_agent
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Caches (or refreshes) the product title a variant belongs to, keyed
    /// per-shop. Called from the products/update webhook handler.
    pub fn upsert_product_title(
        &self,
        shop_id: i64,
        variant_id: i64,
        title: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO product_titles (shop_id, variant_id, title, updated_at) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(shop_id, variant_id) DO UPDATE SET title = excluded.title, updated_at = excluded.updated_at",
            params![shop_id, variant_id, title, now],
        )?;
        Ok(())
    }

    /// Looks up a cached product title by variant id. `None` means the
    /// product has never fired a `products/update` webhook since install (or
    /// this variant id hasn't been seen yet) -- callers fall back to
    /// displaying the raw id.
    pub fn product_title(&self, shop_id: i64, variant_id: i64) -> rusqlite::Result<Option<String>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT title FROM product_titles WHERE shop_id = ?1 AND variant_id = ?2",
            params![shop_id, variant_id],
            |row| row.get(0),
        )
        .optional()
    }

    /// Inserts a `received` row for this webhook delivery unless one already
    /// exists for the same `shopify_webhook_id` (Shopify may redeliver the
    /// same webhook). Returns `true` if this is a fresh delivery that should
    /// actually be acted on, `false` if it's a duplicate that should be
    /// acknowledged as a no-op.
    pub fn record_webhook_received(
        &self,
        shopify_webhook_id: &str,
        shop_domain: &str,
        topic: &str,
        payload_json: &str,
        received_at: i64,
    ) -> rusqlite::Result<bool> {
        let conn = self.0.lock().unwrap();
        let rows_changed = conn.execute(
            "INSERT INTO webhook_log (shopify_webhook_id, shop_domain, topic, payload_json, received_at, status) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'received') \
             ON CONFLICT(shopify_webhook_id) DO NOTHING",
            params![shopify_webhook_id, shop_domain, topic, payload_json, received_at],
        )?;
        Ok(rows_changed > 0)
    }

    pub fn mark_webhook_processed(
        &self,
        shopify_webhook_id: &str,
        processed_at: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE webhook_log SET status = 'processed', processed_at = ?1 WHERE shopify_webhook_id = ?2",
            params![processed_at, shopify_webhook_id],
        )?;
        Ok(())
    }

    /// Drops a shop's recorded storefront activity -- the feed, the history,
    /// the visitor and cart counts -- and nothing else. The shop row, its
    /// tokens, its settings and its subscription all survive, which is the
    /// difference between this and `delete_shop_by_domain`: clearing stale
    /// demo traffic shouldn't uninstall the app or cancel the plan.
    ///
    /// `audit_log` is deliberately left alone; it is append-only by design
    /// and only `shop/redact` may cascade it away.
    pub fn clear_shop_activity(&self, shop_id: i64) -> rusqlite::Result<usize> {
        let conn = self.0.lock().unwrap();
        conn.execute("DELETE FROM events WHERE shop_id = ?1", params![shop_id])
    }

    /// The `shop/redact` webhook's real logic: deletes the shop row, which
    /// cascades to `events` (and, in later phases, `billing_subscriptions`)
    /// via `ON DELETE CASCADE`. Returns the number of shop rows deleted (0
    /// or 1) so the caller can log whether there was anything to delete.
    pub fn delete_shop_by_domain(&self, domain: &str) -> rusqlite::Result<usize> {
        let conn = self.0.lock().unwrap();
        conn.execute("DELETE FROM shops WHERE shop_domain = ?1", params![domain])
    }

    /// The `app/uninstalled` webhook's action: flip `is_active` off and stamp
    /// `uninstalled_at`, leaving the data in place -- deletion is `shop/redact`'s
    /// job, which Shopify fires ~48h after uninstall. A re-install upsert
    /// clears both flags again.
    pub fn mark_shop_uninstalled(&self, domain: &str, now_secs: i64) -> rusqlite::Result<usize> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE shops SET is_active = 0, uninstalled_at = ?1, updated_at = ?1 \
             WHERE shop_domain = ?2",
            params![now_secs, domain],
        )
    }

    const SUBSCRIPTION_COLUMNS: &'static str =
        "id, shop_id, shopify_subscription_gid, usage_line_item_gid, plan_key, status, \
         capped_amount_cents, usage_balance_cents, reported_event_count, created_at, updated_at";

    pub fn insert_pending_subscription(
        &self,
        shop_id: i64,
        gid: &str,
        usage_line_item_gid: Option<&str>,
        plan_key: &str,
        capped_amount_cents: i64,
        now: i64,
    ) -> rusqlite::Result<BillingSubscription> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO billing_subscriptions \
             (shop_id, shopify_subscription_gid, usage_line_item_gid, plan_key, status, capped_amount_cents, usage_balance_cents, reported_event_count, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, 0, 0, ?6, ?6)",
            params![shop_id, gid, usage_line_item_gid, plan_key, capped_amount_cents, now],
        )?;
        let id = conn.last_insert_rowid();
        drop(conn);
        self.find_subscription_by_id(id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    fn find_subscription_by_id(&self, id: i64) -> rusqlite::Result<Option<BillingSubscription>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            &format!(
                "SELECT {} FROM billing_subscriptions WHERE id = ?1",
                Self::SUBSCRIPTION_COLUMNS
            ),
            params![id],
            row_to_subscription,
        )
        .optional()
    }

    /// Most recent subscription for a shop, regardless of status -- used to
    /// find the current plan for usage metering (an old cancelled/declined
    /// one is still useful history but shouldn't be metered against).
    pub fn find_latest_subscription_for_shop(
        &self,
        shop_id: i64,
    ) -> rusqlite::Result<Option<BillingSubscription>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            &format!(
                "SELECT {} FROM billing_subscriptions WHERE shop_id = ?1 ORDER BY id DESC LIMIT 1",
                Self::SUBSCRIPTION_COLUMNS
            ),
            params![shop_id],
            row_to_subscription,
        )
        .optional()
    }

    /// Applied when Shopify's `app_subscriptions/update` webhook fires.
    /// Updates both the subscription row and the denormalized
    /// `shops.billing_status` used by the ingest-gating check, in one place
    /// so they can't drift out of sync.
    pub fn sync_subscription_status(
        &self,
        gid: &str,
        status: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE billing_subscriptions SET status = ?1, updated_at = ?2 WHERE shopify_subscription_gid = ?3",
            params![status, now, gid],
        )?;
        conn.execute(
            "UPDATE shops SET billing_status = ?1, updated_at = ?2 \
             WHERE id = (SELECT shop_id FROM billing_subscriptions WHERE shopify_subscription_gid = ?3)",
            params![status, now, gid],
        )?;
        Ok(())
    }

    /// Writes a shop's billing state directly, keyed by shop id. `set_shop_billing`
    /// is the counterpart to `sync_subscription_status` for reconciliation:
    /// Shopify's `currentAppInstallation { activeSubscriptions }` answer is
    /// keyed by the shop, not by a subscription gid we may never have stored
    /// (an approval that predates our webhook registration), and it carries
    /// the plan's display name, which the webhook alone never persists into
    /// `shops.plan_name` -- the pricing page reads that column.
    pub fn set_shop_billing(
        &self,
        shop_id: i64,
        billing_status: &str,
        plan_name: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE shops SET billing_status = ?1, plan_name = ?2, updated_at = ?3 WHERE id = ?4",
            params![billing_status, plan_name, now, shop_id],
        )?;
        Ok(())
    }

    /// Persists the outcome of a successful usage-overage report to Shopify:
    /// the new cumulative event count already accounted for, and the new
    /// running balance charged this cycle.
    pub fn record_usage_reported(
        &self,
        subscription_id: i64,
        new_reported_event_count: i64,
        new_usage_balance_cents: i64,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE billing_subscriptions SET reported_event_count = ?1, usage_balance_cents = ?2, updated_at = ?3 WHERE id = ?4",
            params![new_reported_event_count, new_usage_balance_cents, now, subscription_id],
        )?;
        Ok(())
    }

    /// Total events for a shop with `received_at >= since_millis`. Used as
    /// an approximation of "events in the current billing cycle", anchored
    /// to the subscription's `created_at` -- a proper implementation would
    /// track Shopify's actual `currentPeriodEnd` per cycle, which isn't
    /// available without an extra webhook/query this MVP doesn't wire up yet.
    pub fn count_events_since(&self, shop_id: i64, since_millis: i64) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM events WHERE shop_id = ?1 AND received_at >= ?2",
            params![shop_id, since_millis],
            |row| row.get(0),
        )
    }

    /// Counts only the *billable* events since `since_millis`: cart adds and
    /// checkout activity. Page views, searches, and collection views are
    /// tracked but never metered -- billing is anchored to commerce signal,
    /// not raw traffic. See `billing::try_report_usage`.
    pub fn count_billable_events_since(
        &self,
        shop_id: i64,
        since_millis: i64,
    ) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM events \
             WHERE shop_id = ?1 AND received_at >= ?2 \
               AND (payload LIKE 'CART_ADD%' \
                 OR payload LIKE 'CHECKOUT_START%' \
                 OR payload LIKE 'CHECKOUT_ERROR%')",
            params![shop_id, since_millis],
            |row| row.get(0),
        )
    }

    pub fn latest_event(&self, shop_id: i64) -> rusqlite::Result<Option<Event>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events \
             WHERE shop_id = ?1 ORDER BY id DESC LIMIT 1",
            params![shop_id],
            row_to_event,
        )
        .optional()
    }

    pub fn events_before(
        &self,
        shop_id: i64,
        before_id: i64,
        limit: u32,
    ) -> rusqlite::Result<Vec<Event>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events              WHERE shop_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![shop_id, before_id, limit], row_to_event)?;
        rows.collect()
    }

    pub fn recent_events_filtered(
        &self,
        shop_id: i64,
        kind: &str,
        limit: u32,
    ) -> rusqlite::Result<Vec<Event>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events              WHERE shop_id = ?1 AND payload LIKE ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![shop_id, format!("%{kind}%"), limit], row_to_event)?;
        rows.collect()
    }

    pub fn events_before_filtered(
        &self,
        shop_id: i64,
        before_id: i64,
        kind: &str,
        limit: u32,
    ) -> rusqlite::Result<Vec<Event>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events              WHERE shop_id = ?1 AND id < ?2 AND payload LIKE ?3 ORDER BY id DESC LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![shop_id, before_id, format!("%{kind}%"), limit],
            row_to_event,
        )?;
        rows.collect()
    }

    /// Most recent events, newest first, for the dashboard's activity feed.
    /// The dashboard hydrates its history from this after a page refresh;
    /// the single-latest-packet endpoint alone can't rebuild a list.
    pub fn add_waitlist_email(&self, email: &str) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "CREATE TABLE IF NOT EXISTS waitlist (email TEXT PRIMARY KEY, created_at INTEGER)",
            [],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO waitlist (email, created_at) VALUES (?1, ?2)",
            rusqlite::params![
                email,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64
            ],
        )?;
        Ok(())
    }

    pub fn waitlist_count(&self) -> rusqlite::Result<i64> {
        let conn = self.0.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM waitlist", [], |r| r.get(0))
    }

    /// All waitlist signups, newest first. Backs the admin-only listing
    /// endpoint -- there is no UI for this, it's a raw dump for spot-checking.
    pub fn list_waitlist_emails(&self) -> rusqlite::Result<Vec<(String, i64)>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT email, created_at FROM waitlist ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// Sets (or replaces) the shop's one live "send a special" offer.
    /// `discount_kind` is `"automatic"` or `"code"` (or `None` for a
    /// banner-only announcement with no discount attached);
    /// `discount_code` is set only alongside `"code"`; `target_path` is
    /// `None` for a storewide offer, or the one page (`/products/<handle>`
    /// or `/collections/<handle>`) it's scoped to.
    #[allow(clippy::too_many_arguments)]
    pub fn set_special_offer(
        &self,
        shop_id: i64,
        headline: &str,
        discount_text: &str,
        created_at: i64,
        expires_at: i64,
        discount_gid: Option<&str>,
        discount_kind: Option<&str>,
        discount_code: Option<&str>,
        target_path: Option<&str>,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO special_offers
                (shop_id, headline, discount_text, created_at, expires_at, discount_gid, discount_kind, discount_code, target_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(shop_id) DO UPDATE SET
                headline = excluded.headline,
                discount_text = excluded.discount_text,
                created_at = excluded.created_at,
                expires_at = excluded.expires_at,
                discount_gid = excluded.discount_gid,
                discount_kind = excluded.discount_kind,
                discount_code = excluded.discount_code,
                target_path = excluded.target_path",
            params![
                shop_id, headline, discount_text, created_at, expires_at,
                discount_gid, discount_kind, discount_code, target_path
            ],
        )?;
        Ok(())
    }

    /// The shop's currently-live offer, if it hasn't expired. `(headline,
    /// discount_text, expires_at, target_path, discount_code)`. Backs both
    /// the storefront banner and the merchant-facing confirmation.
    pub fn active_special_offer(
        &self,
        shop_id: i64,
        now: i64,
    ) -> rusqlite::Result<Option<(String, String, i64, Option<String>, Option<String>)>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT headline, discount_text, expires_at, target_path, discount_code
             FROM special_offers WHERE shop_id = ?1 AND expires_at > ?2",
            params![shop_id, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
    }

    /// Removes the shop's live special outright -- for when the merchant
    /// ends it early from the dashboard. The storefront banner and
    /// `/app/discount` both stop showing it on their next poll. Deleting the
    /// backing Shopify discount is the caller's job, done first.
    pub fn clear_special_offer(&self, shop_id: i64) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "DELETE FROM special_offers WHERE shop_id = ?1",
            params![shop_id],
        )?;
        Ok(())
    }

    /// The real Shopify discount backing the shop's *previous* special, if
    /// it's still running -- `(gid, kind)` -- so a new "send a special" can
    /// end it (with the delete mutation matching its kind) instead of
    /// letting two discounts silently stack at checkout.
    pub fn active_special_offer_discount(
        &self,
        shop_id: i64,
        now: i64,
    ) -> rusqlite::Result<Option<(String, String)>> {
        let conn = self.0.lock().unwrap();
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT discount_gid, discount_kind FROM special_offers
                 WHERE shop_id = ?1 AND expires_at > ?2",
                params![shop_id, now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(gid, kind)| Some((gid?, kind?))))
    }

    /// The backing discount for the shop's special regardless of whether its
    /// timer has elapsed -- for "Stop", where the merchant is killing it on
    /// purpose and we must delete it even if it's a minute past `expires_at`.
    pub fn special_offer_discount_any(
        &self,
        shop_id: i64,
    ) -> rusqlite::Result<Option<(String, String)>> {
        let conn = self.0.lock().unwrap();
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT discount_gid, discount_kind FROM special_offers WHERE shop_id = ?1",
                params![shop_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(gid, kind)| Some((gid?, kind?))))
    }

    /// The shop's IndexNow ownership key, generating and persisting one on
    /// first use. Stable for the life of the shop -- IndexNow verifies a
    /// submission by fetching this exact value back from the shop's own
    /// domain, so it can never change silently underneath a prior submission.
    pub fn get_or_create_indexnow_key(&self, shop_id: i64) -> rusqlite::Result<String> {
        let conn = self.0.lock().unwrap();
        let existing: Option<String> = conn
            .query_row(
                "SELECT key_value FROM indexnow_keys WHERE shop_id = ?1",
                params![shop_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(key) = existing {
            return Ok(key);
        }

        let key: String = (0..32)
            .map(|_| format!("{:x}", rand::random::<u8>() & 0x0f))
            .collect();
        conn.execute(
            "INSERT INTO indexnow_keys (shop_id, key_value) VALUES (?1, ?2)
             ON CONFLICT(shop_id) DO NOTHING",
            params![shop_id, key],
        )?;
        // Handles the race where two requests both found no key and both
        // tried to create one -- re-read so both callers agree on whichever
        // one actually landed first.
        conn.query_row(
            "SELECT key_value FROM indexnow_keys WHERE shop_id = ?1",
            params![shop_id],
            |r| r.get(0),
        )
    }

    pub fn recent_events(&self, shop_id: i64, limit: u32) -> rusqlite::Result<Vec<Event>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events \
             WHERE shop_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![shop_id, limit], row_to_event)?;
        rows.collect()
    }

    /// The activity feed without the housekeeping signals: PERF (page-speed
    /// samples) fire once per page load and would swamp real activity and
    /// the merchant's feed if left in.
    pub fn recent_events_activity(&self, shop_id: i64, limit: u32) -> rusqlite::Result<Vec<Event>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, payload, checksum_valid, received_at, user_agent FROM events \
             WHERE shop_id = ?1 AND payload NOT LIKE 'PERF:%' AND payload NOT LIKE '%|PERF:%' \
             ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![shop_id, limit], row_to_event)?;
        rows.collect()
    }

    // ---------------------------------------------------------------------
    // Permission Registry (store_settings)
    // ---------------------------------------------------------------------

    /// Current toggles for a shop. A shop with no row yet returns the safe
    /// default (Scout Mode: every autonomous flag off).
    pub fn store_settings(&self, shop_id: i64) -> rusqlite::Result<StoreSettings> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT shop_id, autonomous_price_change, autonomous_sale_push, \
             autonomous_seo_update, autonomous_fill_seo, autonomous_fill_alt, \
             scout_watch_spikes, scout_check_links, scout_mode_only, \
             search_console_onboarded, updated_at, updated_by \
             FROM store_settings WHERE shop_id = ?1",
            params![shop_id],
            row_to_store_settings,
        )
        .optional()
        .map(|opt| opt.unwrap_or_else(|| StoreSettings::default_for(shop_id)))
    }

    /// Upserts one toggle by name. Unknown keys are rejected by the caller
    /// (control.rs), not here.
    pub fn set_store_setting(
        &self,
        shop_id: i64,
        column: &str,
        value: bool,
        updated_by: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        // column is from a fixed allow-list in control.rs, never user input.
        let sql = format!(
            "INSERT INTO store_settings (shop_id, {column}, updated_at, updated_by) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(shop_id) DO UPDATE SET {column} = ?2, updated_at = ?3, updated_by = ?4"
        );
        conn.execute(&sql, params![shop_id, value as i64, now, updated_by])?;
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Scout feed (ai_alerts)
    // ---------------------------------------------------------------------

    /// Inserts a pending alert. The partial unique index on
    /// (shop_id, dedupe_key) where status='pending' means a repeat of the
    /// same suggestion while one is still open is silently ignored.
    ///
    /// It also respects a recent decision: once the merchant has approved or
    /// dismissed a suggestion, the same `dedupe_key` won't be re-created for
    /// `ALERT_REDECIDE_COOLDOWN_MS`. Without this, a rule-based finding whose
    /// underlying weekly condition is still true (e.g. "carts filling, no
    /// checkouts") gets a fresh pending row on every insights poll and the
    /// pop-up comes back on every refresh.
    pub fn insert_alert(
        &self,
        shop_id: i64,
        alert_type: &str,
        severity: &str,
        title: &str,
        detail: &str,
        recommended_action_json: &str,
        dedupe_key: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        const ALERT_REDECIDE_COOLDOWN_MS: i64 = 14 * 24 * 3600 * 1000;
        let conn = self.0.lock().unwrap();

        if !dedupe_key.is_empty() {
            let handled_recently: Option<bool> = conn
                .query_row(
                    "SELECT 1 FROM ai_alerts \
                     WHERE shop_id = ?1 AND dedupe_key = ?2 AND status != 'pending' \
                       AND resolved_at IS NOT NULL AND resolved_at > ?3 LIMIT 1",
                    params![shop_id, dedupe_key, now - ALERT_REDECIDE_COOLDOWN_MS],
                    |_| Ok(true),
                )
                .optional()?;
            if handled_recently.unwrap_or(false) {
                return Ok(());
            }
        }

        conn.execute(
            "INSERT INTO ai_alerts \
             (shop_id, severity, alert_type, title, detail, recommended_action_json, dedupe_key, status, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8) \
             ON CONFLICT DO NOTHING",
            params![shop_id, severity, alert_type, title, detail, recommended_action_json, dedupe_key, now],
        )?;
        Ok(())
    }

    pub fn alerts_by_status(
        &self,
        shop_id: i64,
        status: &str,
        limit: u32,
    ) -> rusqlite::Result<Vec<Alert>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, shop_id, session_id, severity, alert_type, title, detail, \
             recommended_action_json, status, created_at, resolved_by, resolved_at \
             FROM ai_alerts WHERE shop_id = ?1 AND status = ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![shop_id, status, limit], row_to_alert)?;
        rows.collect()
    }

    pub fn find_alert(&self, shop_id: i64, alert_id: i64) -> rusqlite::Result<Option<Alert>> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id, shop_id, session_id, severity, alert_type, title, detail, \
             recommended_action_json, status, created_at, resolved_by, resolved_at \
             FROM ai_alerts WHERE shop_id = ?1 AND id = ?2",
            params![shop_id, alert_id],
            row_to_alert,
        )
        .optional()
    }

    /// Moves an alert out of `pending`. Returns the number of rows changed
    /// (0 if it was already resolved — the caller treats that as a no-op).
    pub fn resolve_alert(
        &self,
        shop_id: i64,
        alert_id: i64,
        new_status: &str,
        resolved_by: &str,
        now: i64,
    ) -> rusqlite::Result<usize> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "UPDATE ai_alerts SET status = ?1, resolved_by = ?2, resolved_at = ?3 \
             WHERE shop_id = ?4 AND id = ?5 AND status = 'pending'",
            params![new_status, resolved_by, now, shop_id, alert_id],
        )
    }

    // ---------------------------------------------------------------------
    // Audit log (append-only)
    // ---------------------------------------------------------------------

    pub fn append_audit(
        &self,
        shop_id: i64,
        actor: &str,
        action: &str,
        reason: Option<&str>,
        payload_json: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO audit_log (shop_id, actor, action, reason, payload_json, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![shop_id, actor, action, reason, payload_json, now],
        )?;
        Ok(())
    }

    pub fn recent_audit(&self, shop_id: i64, limit: u32) -> rusqlite::Result<Vec<AuditEntry>> {
        let conn = self.0.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, actor, action, reason, payload_json, created_at \
             FROM audit_log WHERE shop_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![shop_id, limit], |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                actor: row.get(1)?,
                action: row.get(2)?,
                reason: row.get(3)?,
                payload_json: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        rows.collect()
    }
}

fn row_to_shop(row: &Row) -> rusqlite::Result<Shop> {
    Ok(Shop {
        id: row.get(0)?,
        shop_domain: row.get(1)?,
        access_token: row.get(2)?,
        scopes: row.get(3)?,
        tracking_token: row.get(4)?,
        is_active: row.get::<_, i64>(5)? != 0,
        billing_status: row.get(6)?,
        plan_name: row.get(7)?,
        installed_at: row.get(8)?,
        uninstalled_at: row.get(9)?,
        updated_at: row.get(10)?,
        token_expires_at: row.get(11)?,
        refresh_token: row.get(12)?,
        refresh_token_expires_at: row.get(13)?,
    })
}

fn row_to_subscription(row: &Row) -> rusqlite::Result<BillingSubscription> {
    Ok(BillingSubscription {
        id: row.get(0)?,
        shop_id: row.get(1)?,
        shopify_subscription_gid: row.get(2)?,
        usage_line_item_gid: row.get(3)?,
        plan_key: row.get(4)?,
        status: row.get(5)?,
        capped_amount_cents: row.get(6)?,
        usage_balance_cents: row.get(7)?,
        reported_event_count: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_store_settings(row: &Row) -> rusqlite::Result<StoreSettings> {
    Ok(StoreSettings {
        shop_id: row.get(0)?,
        autonomous_price_change: row.get::<_, i64>(1)? != 0,
        autonomous_sale_push: row.get::<_, i64>(2)? != 0,
        autonomous_seo_update: row.get::<_, i64>(3)? != 0,
        autonomous_fill_seo: row.get::<_, i64>(4)? != 0,
        autonomous_fill_alt: row.get::<_, i64>(5)? != 0,
        scout_watch_spikes: row.get::<_, i64>(6)? != 0,
        scout_check_links: row.get::<_, i64>(7)? != 0,
        scout_mode_only: row.get::<_, i64>(8)? != 0,
        search_console_onboarded: row.get::<_, i64>(9)? != 0,
        updated_at: row.get(10)?,
        updated_by: row.get(11)?,
    })
}

fn row_to_alert(row: &Row) -> rusqlite::Result<Alert> {
    Ok(Alert {
        id: row.get(0)?,
        shop_id: row.get(1)?,
        session_id: row.get(2)?,
        severity: row.get(3)?,
        alert_type: row.get(4)?,
        title: row.get(5)?,
        detail: row.get(6)?,
        recommended_action_json: row.get(7)?,
        status: row.get(8)?,
        created_at: row.get(9)?,
        resolved_by: row.get(10)?,
        resolved_at: row.get(11)?,
    })
}

fn row_to_event(row: &Row) -> rusqlite::Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        shop_id: row.get(1)?,
        payload: row.get(2)?,
        checksum_valid: row.get::<_, i64>(3)? != 0,
        received_at: row.get(4)?,
        user_agent: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_creates_then_updates_same_shop() {
        let db = Db::open_in_memory().unwrap();

        let first = db
            .upsert_shop("test.myshopify.com", "token-a", "read_orders", 100)
            .unwrap();
        assert_eq!(first.access_token, "token-a");
        let tracking_token = first.tracking_token.clone();

        let second = db
            .upsert_shop(
                "test.myshopify.com",
                "token-b",
                "read_orders,write_products",
                200,
            )
            .unwrap();
        assert_eq!(
            second.id, first.id,
            "re-install must update, not duplicate, the shop row"
        );
        assert_eq!(second.access_token, "token-b");
        assert_eq!(
            second.installed_at, first.installed_at,
            "a still-active shop re-authorizing keeps its original install date"
        );
        assert_eq!(
            second.tracking_token, tracking_token,
            "tracking_token must stay stable across re-installs"
        );
    }

    #[test]
    fn clearing_activity_keeps_the_install_and_the_subscription() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("busy.myshopify.com", "token", "read_products", 100)
            .unwrap();
        db.insert_event(shop.id, b"{}", true, 200).unwrap();
        db.insert_event(shop.id, b"{}", true, 201).unwrap();
        db.insert_pending_subscription(shop.id, "gid://sub/1", None, "growth", 15_000, 300)
            .unwrap();

        let cleared = db.clear_shop_activity(shop.id).unwrap();
        assert_eq!(cleared, 2, "both events go");

        // The point of this method: the shop is still installed and still
        // paying afterwards.
        let after = db.find_shop_by_domain("busy.myshopify.com").unwrap().unwrap();
        assert_eq!(after.access_token, "token");
        assert_eq!(
            after.tracking_token, shop.tracking_token,
            "the storefront tracker's token must survive"
        );
        assert!(
            db.find_latest_subscription_for_shop(shop.id).unwrap().is_some(),
            "clearing demo traffic must not cancel the plan"
        );
    }

    #[test]
    fn reinstalling_after_uninstall_restarts_the_grace_period() {
        let db = Db::open_in_memory().unwrap();

        let first = db
            .upsert_shop("came-back.myshopify.com", "token-a", "read_orders", 100)
            .unwrap();
        db.0.lock()
            .unwrap()
            .execute(
                "UPDATE shops SET billing_status = 'active' WHERE id = ?1",
                params![first.id],
            )
            .unwrap();
        db.mark_shop_uninstalled("came-back.myshopify.com", 500).unwrap();

        // Reinstalling long after the original grace period would have
        // expired must not leave the shop permanently locked out: this is
        // a fresh start, not a token refresh.
        let reinstalled = db
            .upsert_shop("came-back.myshopify.com", "token-b", "read_orders", 999_999)
            .unwrap();

        assert_eq!(reinstalled.id, first.id);
        assert_eq!(
            reinstalled.installed_at, 999_999,
            "a reinstall after uninstall must restart the grace period from now"
        );
        assert_eq!(
            reinstalled.billing_status, None,
            "a reinstall after uninstall must not carry over a stale billing status"
        );
        assert!(
            !db.store_settings(first.id).unwrap().search_console_onboarded,
            "onboarding must run again: uninstalling strips the theme embed, so a \
             returning merchant has to be walked through switching it back on"
        );
    }

    #[test]
    fn events_are_scoped_and_cascade_deleted_with_their_shop() {
        let db = Db::open_in_memory().unwrap();
        let shop_a = db
            .upsert_shop("a.myshopify.com", "tok-a", "read_orders", 1)
            .unwrap();
        let shop_b = db
            .upsert_shop("b.myshopify.com", "tok-b", "read_orders", 1)
            .unwrap();

        db.insert_event(shop_a.id, &[1u8; 40], true, 10).unwrap();
        db.insert_event(shop_b.id, &[2u8; 40], true, 20).unwrap();

        let latest_a = db.latest_event(shop_a.id).unwrap().unwrap();
        assert_eq!(
            latest_a.payload,
            vec![1u8; 40],
            "shop A must not see shop B's event"
        );

        let conn = db.0.lock().unwrap();
        conn.execute("DELETE FROM shops WHERE id = ?1", params![shop_a.id])
            .unwrap();
        drop(conn);

        assert!(
            db.latest_event(shop_a.id).unwrap().is_none(),
            "ON DELETE CASCADE must remove events with their shop"
        );
        assert!(
            db.latest_event(shop_b.id).unwrap().is_some(),
            "deleting shop A must not affect shop B's events"
        );
    }

    #[test]
    fn billable_count_excludes_page_views_and_searches() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("m.myshopify.com", "tok", "read_products", 1)
            .unwrap();

        let ev = |s: &str| {
            let mut p = [0u8; 40];
            p[..s.len()].copy_from_slice(s.as_bytes());
            p
        };
        db.insert_event(shop.id, &ev("PAGE_VIEW:/products/hat"), true, 100)
            .unwrap();
        db.insert_event(shop.id, &ev("PAGE_VIEW:/"), true, 101)
            .unwrap();
        db.insert_event(shop.id, &ev("SEARCH:boots"), true, 102)
            .unwrap();
        db.insert_event(shop.id, &ev("CART_ADD:SKU_1"), true, 103)
            .unwrap();
        db.insert_event(shop.id, &ev("CHECKOUT_START"), true, 104)
            .unwrap();
        db.insert_event(shop.id, &ev("CHECKOUT_ERROR:card"), true, 105)
            .unwrap();

        assert_eq!(db.count_events_since(shop.id, 0).unwrap(), 6);
        assert_eq!(
            db.count_billable_events_since(shop.id, 0).unwrap(),
            3,
            "only cart + checkout events are metered"
        );
        assert_eq!(
            db.count_billable_events_since(shop.id, 104).unwrap(),
            2,
            "since-filter still applies to the billable count"
        );
    }

    #[test]
    fn removing_a_store_takes_everything_held_about_it() {
        let db = Db::open_in_memory().expect("db");
        let (site_id, _) = db.upsert_site("going.test", 0).expect("site");
        let (stays, _) = db.upsert_site("staying.test", 0).expect("site");

        db.insert_site_event(site_id, "v1", "view", "/a", Some("A"), None, Some("Mac"), 10).unwrap();
        db.insert_site_event(stays, "v2", "view", "/b", Some("B"), None, Some("Mac"), 10).unwrap();
        db.start_offer(site_id, None, "SAVE10", "Ten", "percent", "10", "all", "", 10, 9_999).unwrap();
        db.log_action(site_id, "You", "Did a thing", None, 10).unwrap();
        db.put_site_connection(site_id, "WooCommerce", "ck_x", "cs_y", Some("read_write"), 10).unwrap();

        db.delete_site_everything(site_id).unwrap();

        assert!(db.site_by_key("nothing").unwrap().is_none());
        assert_eq!(db.site_feed(site_id, 50).unwrap().len(), 0, "its visits go with it");
        assert!(db.running_offer(site_id, 50).unwrap().is_none(), "its discounts too");
        assert_eq!(db.recent_actions(site_id, 50).unwrap().len(), 0);
        assert!(db.site_connection(site_id).unwrap().is_none(), "and the keys it gave us");

        // The store standing beside it is untouched.
        assert_eq!(db.site_feed(stays, 50).unwrap().len(), 1);
    }

    #[test]
    fn deleting_an_account_takes_its_stores_with_it() {
        let db = Db::open_in_memory().expect("db");
        let mine = db.create_account("me@shop.test", "hash", 0).unwrap();
        let theirs = db.create_account("them@shop.test", "hash", 0).unwrap();

        let (a, _) = db.upsert_site("mine.test", 0).unwrap();
        let (b, _) = db.upsert_site("theirs.test", 0).unwrap();
        db.claim_site(a, mine).unwrap();
        db.claim_site(b, theirs).unwrap();
        db.insert_site_event(a, "v", "view", "/x", None, None, None, 10).unwrap();
        db.insert_site_event(b, "v", "view", "/x", None, None, None, 10).unwrap();

        db.delete_account_everything(mine).unwrap();

        assert!(db.account_by_email("me@shop.test").unwrap().is_none());
        assert_eq!(db.site_ids_for_account(mine).unwrap().len(), 0);
        assert_eq!(db.site_feed(a, 50).unwrap().len(), 0);

        // Somebody else's account is not collateral.
        assert!(db.account_by_email("them@shop.test").unwrap().is_some());
        assert_eq!(db.site_ids_for_account(theirs).unwrap(), vec![b]);
        assert_eq!(db.site_feed(b, 50).unwrap().len(), 1);
    }

    #[test]
    fn clear_special_offer_removes_the_live_special() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("special.myshopify.com", "tok", "write_discounts", 1)
            .unwrap();

        db.set_special_offer(
            shop.id,
            "20% off everything",
            "20% off",
            1_000,
            9_999_999_999_999,
            Some("gid://shopify/DiscountAutomaticNode/1"),
            Some("automatic"),
            None,
            None,
        )
        .unwrap();
        assert!(db.active_special_offer(shop.id, 2_000).unwrap().is_some());

        db.clear_special_offer(shop.id).unwrap();
        assert!(
            db.active_special_offer(shop.id, 2_000).unwrap().is_none(),
            "the banner source must be gone after clear"
        );
        assert!(
            db.active_special_offer_discount(shop.id, 2_000).unwrap().is_none(),
            "the backing-discount lookup must be gone too"
        );

        // Clearing again when there's nothing is a harmless no-op.
        db.clear_special_offer(shop.id).unwrap();
    }

    #[test]
    fn a_decided_alert_is_not_recreated_during_the_cooldown() {
        let db = Db::open_in_memory().unwrap();
        let shop = db
            .upsert_shop("carts.myshopify.com", "tok", "read_products", 1)
            .unwrap();
        let now = 1_000_000_000_000i64;

        // First surfacing of the finding.
        db.insert_alert(shop.id, "sale_push", "medium", "Carts filling", "…", "{}", "sale_push:top-items", now)
            .unwrap();
        let a = db.alerts_by_status(shop.id, "pending", 10).unwrap();
        assert_eq!(a.len(), 1);

        // Merchant dismisses it.
        db.resolve_alert(shop.id, a[0].id, "dismissed", "merchant", now + 1_000)
            .unwrap();

        // Next insights poll, same underlying condition — must NOT come back.
        db.insert_alert(shop.id, "sale_push", "medium", "Carts filling", "…", "{}", "sale_push:top-items", now + 2_000)
            .unwrap();
        assert_eq!(
            db.alerts_by_status(shop.id, "pending", 10).unwrap().len(),
            0,
            "a suggestion the merchant just acted on shouldn't reappear every poll"
        );

        // After the cooldown window it may surface again.
        let later = now + 15 * 24 * 3600 * 1000;
        db.insert_alert(shop.id, "sale_push", "medium", "Carts filling", "…", "{}", "sale_push:top-items", later)
            .unwrap();
        assert_eq!(db.alerts_by_status(shop.id, "pending", 10).unwrap().len(), 1);
    }
}
