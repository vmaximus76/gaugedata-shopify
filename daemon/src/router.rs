use std::io::Cursor;

use tiny_http::{Header, Method, Request, Response};

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;
use crate::shopify_client::ShopifyClient;
use crate::{
    actions, billing, control, indexnow, oauth, product_sync, products, seo, telemetry, webhooks,
};

/// Everything a request handler might need. Cloning is cheap: `Config` and
/// `ShopifyClient` are small, and `Db` is an `Arc` internally.
#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub shopify: std::sync::Arc<ShopifyClient>,
}

fn header_value(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.to_string())
}

fn path_only(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

/// Routes one request to its handler and writes the response. Takes
/// `Request` by value since `tiny_http::Request::respond` consumes it, so
/// this is the one place in the daemon allowed to call `.respond()`.
pub fn dispatch(mut request: Request, state: &AppState) {
    // Captured once, up front, since handlers take `&mut request` and this
    // is needed again after they run to build the final CORS headers.
    let origin = header_value(&request, "Origin");

    if request.method() == &Method::Options {
        let mut response = Response::empty(204);
        response.add_header(
            Header::from_bytes(
                &b"Access-Control-Allow-Methods"[..],
                &b"POST, GET, OPTIONS"[..],
            )
            .unwrap(),
        );
        // Listed explicitly rather than "*" -- the Fetch spec does not treat
        // "*" as a wildcard for Allow-Headers on credentialed requests (see
        // apply_cors's doc comment), so a wildcard here would silently fail
        // to actually authorize the Authorization header App Bridge sends.
        response.add_header(
            Header::from_bytes(
                &b"Access-Control-Allow-Headers"[..],
                &b"Authorization, Content-Type, X-Gauge-Shop-Token, ngrok-skip-browser-warning"[..],
            )
            .unwrap(),
        );
        response = apply_cors(response, origin.as_deref());
        let _ = request.respond(response);
        return;
    }

    let path = path_only(request.url()).to_string();
    let method = request.method().clone();

    // Each service answers only its own product's routes. Not a security
    // boundary -- every route still enforces its own auth -- but a
    // standalone host has no business offering Shopify's OAuth, and the
    // reverse. See product.rs; unset PRODUCT still serves everything.
    if !crate::product::serves(state.config.product, &method, &path) {
        let _ = request.respond(apply_cors(
            Response::from_string("not found").with_status_code(404),
            origin.as_deref(),
        ));
        return;
    }

    // The embedded dashboard lives on its own domain (dash.gaugedata.app),
    // but Shopify Admin's nav menu resolves every relative href it's given
    // against application_url's origin (api.gaugedata.app), not wherever the
    // iframe currently sits -- confirmed by watching a real click land on
    // api.gaugedata.app/action. `/` and `/scout` are also already taken here
    // by other content (the pre-launch splash page and the standalone
    // product's own routes), so the dashboard can't just be given the root.
    // `/embed*` is a free prefix reverse-proxied straight through to the
    // dashboard, byte for byte, so the whole app lives on one origin without
    // moving the dashboard's own deploy.
    if method == Method::Get && (path == "/embed" || path.starts_with("/embed/") || path.starts_with("/assets/")) {
        let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
        // /assets/* is already the real path the dashboard serves it at --
        // only /embed itself needs the prefix stripped off first.
        let upstream_path: &str = if path.starts_with("/assets/") {
            &path
        } else {
            path.strip_prefix("/embed").filter(|p| !p.is_empty()).unwrap_or("/")
        };
        let sep = if query.is_empty() { "" } else { "?" };
        let target = format!("{}{upstream_path}{sep}{query}", state.config.dashboard_url.trim_end_matches('/'));
        let response = proxy_get(&target);
        let _ = request.respond(apply_cors(response, origin.as_deref()));
        return;
    }

    let result: Result<Response<Cursor<Vec<u8>>>, AppError> = match (&method, path.as_str()) {
        (Method::Post, "/") => telemetry::handle_ingest(&mut request, &state.db, &state.config, &state.shopify)
            .map(Response::from_data),

        (Method::Get, "/") => {
            if request.url().contains("token=") {
                telemetry::handle_read(&request, &state.db).map(Response::from_data)
            } else {
                Ok(html_response(PAGE_LANDING))
            }
        }

        (Method::Get, "/storefront/config") => {
            let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            telemetry::handle_storefront_config(query, &state.db, &state.config)
                .map(Response::from_data)
        }

        // App-proxy-forwarded (see shopify.app.toml's [app_proxy]) --
        // Shopify routes https://{merchant domain}/apps/gaugedata/* here as
        // /proxy/*, which is what lets the IndexNow key file be served from
        // the merchant's own domain instead of one GaugeData controls.
        (Method::Get, p) if p.starts_with("/proxy/") => {
            indexnow::handle_proxy_key_file(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/app/telemetry") => {
            telemetry::handle_app_read(&request, &state.db, &state.config).map(Response::from_data)
        }

        (Method::Get, "/app/events") => {
            telemetry::handle_app_events(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/app/discount") => {
            telemetry::handle_app_discount(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/app/shop") => {
            telemetry::handle_app_shop(&request, &state.db, &state.config, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/app/summary") => {
            telemetry::handle_app_summary(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/app/insights") => {
            actions::handle_app_insights(&request, &state.db, &state.config, state.shopify.clone())
                .map(Response::from_data)
        }

        (Method::Post, "/waitlist") => {
            telemetry::handle_waitlist(&mut request, &state.db).map(Response::from_data)
        }

        (Method::Get, "/waitlist") => Ok(html_response(PAGE_WAITLIST)),

        (Method::Get, "/admin/waitlist") => {
            telemetry::handle_admin_waitlist(&request, &state.config, &state.db)
                .map(Response::from_data)
        }

        (Method::Get, "/admin/reset-shop") => {
            telemetry::handle_admin_reset_shop(&request, &state.config, &state.db)
                .map(Response::from_data)
        }

        (Method::Get, "/admin/clear-activity") => {
            telemetry::handle_admin_clear_activity(&request, &state.config, &state.db)
                .map(Response::from_data)
        }

        (Method::Get, "/admin/diag") => {
            telemetry::handle_admin_diag(&request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/admin/activate-pixel") => {
            telemetry::handle_admin_activate_pixel(&request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/admin/purge-discounts") => {
            telemetry::handle_admin_purge_discounts(&request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        // The standalone front door: any shop, no account, no install.
        // Bare `/scan` is the page a person lands on; `/scan?url=` is what
        // that page calls. One route, because it is one thing to a visitor.
        (Method::Get, "/scan") => {
            match request.url().split_once('?') {
                Some((_, q)) if q.contains("url=") => {
                    crate::scan::handle_scan(q).map(Response::from_data)
                }
                _ => Ok(html_response(PAGE_SCAN)),
            }
        }

        // The console. `?site=` says which shop it is looking at; without
        // one it offers the free check instead of pretending to have data.
        (Method::Get, "/app") => Ok(html_response(PAGE_APP)),

        // The one line, and what it reports.
        (Method::Get, "/t.js") => Ok(js_response(crate::tracker::TRACKER_JS)),

        (Method::Post, "/t") => {
            crate::tracker::handle_ingest(&mut request, &state.db).map(Response::from_data)
        }

        // ---- accounts ----
        (Method::Post, "/account/signup") => crate::accounts::handle_signup(
            &mut request,
            &state.db,
            state.config.app_url.starts_with("https://"),
        ),

        (Method::Post, "/account/signin") => crate::accounts::handle_signin(
            &mut request,
            &state.db,
            state.config.app_url.starts_with("https://"),
        ),

        (Method::Post, "/site/forget") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::accounts::handle_forget_site(&request, &q, &state.db).map(Response::from_data)
        }

        (Method::Post, "/account/password") => crate::accounts::handle_change_password(&mut request, &state.db),

        (Method::Post, "/account/forgot") => crate::accounts::handle_forgot(&mut request, &state.db, &state.config),

        (Method::Post, "/account/reset") => crate::accounts::handle_reset(
            &mut request,
            &state.db,
            state.config.app_url.starts_with("https://"),
        ),

        (Method::Get, "/account/providers") => Ok(crate::accounts::handle_providers(&state.config)),

        (Method::Get, "/account/google/start") => crate::accounts::handle_google_start(
            &state.config,
            state.config.app_url.starts_with("https://"),
        ),

        (Method::Get, "/account/google/callback") => Ok(crate::accounts::handle_google_callback(
            &request,
            request.url().split_once('?').map(|(_, q)| q).unwrap_or(""),
            &state.db,
            &state.config,
            state.config.app_url.starts_with("https://"),
        )),

        (Method::Post, "/account/forget") => crate::accounts::handle_forget_account(
            &mut request,
            &state.db,
            state.config.app_url.starts_with("https://"),
        ),

        (Method::Post, "/account/signout") => crate::accounts::handle_signout(&mut request, &state.db),

        (Method::Get, "/account") => crate::accounts::handle_me(&request, &state.db, &state.config.owner_emails),

        (Method::Post, "/billing/checkout") => {
            crate::billing_stripe::handle_checkout(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Post, "/webhooks/stripe") => {
            crate::billing_stripe::handle_webhook(&mut request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/site") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::tracker::handle_site(&request, &q, &state.db, state.config.tracker_url.as_str(), &state.config.owner_emails).map(Response::from_data)
        }

        // The description a shop should have, hosted: a real fetchable file
        // for Search Console, and what the pasted line reads to fill gaps.
        // The catalogue as a machine feed: agents, comparison tools, and
        // anything else that wants name-price-url in one document.
        (Method::Get, "/catalog.json") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::graph::handle_catalog(&q, &state.db).map(|body| {
                let mut response = Response::from_data(body);
                if let Ok(header) = Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"application/json; charset=utf-8"[..],
                ) {
                    response.add_header(header);
                }
                response
            })
        }

        // The file AI assistants look for, built from the same description
        // the search engines get. Markdown, one store per key.
        (Method::Get, "/llms.txt") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::graph::handle_llms(&q, &state.db).map(|body| {
                let mut response = Response::from_data(body);
                if let Ok(header) = Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"text/markdown; charset=utf-8"[..],
                ) {
                    response.add_header(header);
                }
                response
            })
        }

        (Method::Get, "/g") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::graph::handle_graph(&q, &state.db).map(Response::from_data)
        }

        (Method::Get, "/feed") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::tracker::handle_feed(&q, &state.db).map(Response::from_data)
        }

        #[cfg(feature = "rehearsal")]
        (Method::Get, "/rehearse/visitors") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::tracker::handle_rehearse_visitors(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        // Asked for by the pages themselves, and by browsers that go looking
        // for /favicon.ico whatever the markup says.
        (Method::Get, "/favicon-32.png") | (Method::Get, "/favicon.ico") => {
            Ok(icon(ICON_32))
        }

        (Method::Get, "/apple-touch-icon.png")
        | (Method::Get, "/apple-touch-icon-precomposed.png") => Ok(icon(ICON_APPLE)),

        (Method::Get, "/products") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_products(&request, &q, &state.db, &state.config, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Get, "/actions") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_actions(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Get, "/today") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::tracker::handle_today(&q, &state.db).map(Response::from_data)
        }

        (Method::Get, "/live") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::tracker::handle_live(&q, &state.db).map(Response::from_data)
        }

        // ---- paying, then signing up ----
        //
        // The front door is a button on the marketing site. No account
        // exists yet at this point and none is needed: they pay, and the
        // account is made afterwards from the session Stripe hands back.
        // Where the plans are chosen. The marketing site will grow its own
        // buttons; until then this is the page they point at, and it stays
        // as the honest fallback for anyone who lands here directly.
        (Method::Get, "/plans") => Ok(html_response(PAGE_PLANS)),

        // The Shopify app's own prices. Deliberately not /plans: that one is
        // the standalone's, linked from its scan page and its console, and
        // the two products charge differently.
        (Method::Get, "/pricing") => Ok(html_response(PAGE_PRICING)),

        // The walkthrough handed to Shopify's reviewers. noindex, and linked
        // from nowhere -- it exists so the submission form has a URL to point
        // at without the video needing a YouTube account.
        // What `application_url` points at -- see oauth::handle_entry.
        (Method::Get, "/entry") => {
            let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            oauth::handle_entry(query, &state.config, &state.db).map(|action| match action {
                oauth::EntryAction::Redirect(url) => redirect(url),
                oauth::EntryAction::TopLevelOAuth(html) => html_response(&html),
            })
        }

        (Method::Get, "/logo.svg") => Ok(svg(LOGO_SVG)),
        (Method::Get, "/review") => Ok(html_response(PAGE_REVIEW)),
        (Method::Get, "/media/app_review_flow.mp4") => Ok(video(REVIEW_VIDEO)),

        (Method::Get, "/subscribe") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            crate::signup_flow::handle_subscribe(q, &state.config).map(redirect)
        }

        (Method::Get, "/welcome") => Ok(html_response(PAGE_APP)),

        (Method::Get, "/welcome/info") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::signup_flow::handle_info(&q, &state.db, &state.config)
        }

        (Method::Post, "/welcome") => crate::signup_flow::handle_claim(
            &mut request,
            &state.db,
            &state.config,
            state.config.app_url.starts_with("https://"),
        ),

        // ---- Live discount ----
        (Method::Get, "/offer") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::offers::handle_get(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        // What the pasted line asks for on every page, so it can draw the
        // banner. Public, like everything else the line reads.
        (Method::Get, "/offer/live") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::offers::handle_live(&q, &state.db).map(Response::from_data)
        }

        (Method::Get, "/offer/targets") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::offers::handle_targets(&request, &q, &state.db, &state.config, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/offer") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::offers::handle_create(&mut request, &q, &state.db, &state.config, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/offer/stop") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::offers::handle_stop(&mut request, &q, &state.db, &state.config, &state.config.owner_emails)
                .map(Response::from_data)
        }

        // ---- Live Scout ----
        (Method::Get, "/dismissed") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_dismissed_get(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/dismissed") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_dismissed_set(&mut request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Get, "/scout") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_get(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/scout/setting") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_setting(&mut request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/scout/run") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_run(&request, &q, &state.db, &state.config, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/scout/review") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::scout_api::handle_review(&mut request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        // ---- connecting a store ----
        //
        // The owner approves this on their own site. We send them there,
        // their WordPress asks them, and their store posts the keys back to
        // /connect/woo/callback -- which is why that one is a POST from a
        // server, not from anybody's browser.
        (Method::Get, "/connect/woo") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::woo::handle_start(&request, &q, &state.db, &state.config.app_url, &state.config.owner_emails).map(redirect)
        }

        // Walking the connection without a WooCommerce install. Off unless
        // DEMO_CONNECT is set, which it never is for a customer.
        #[cfg(feature = "rehearsal")]
        (Method::Get, "/connect/woo/rehearse") => {
            if !state.config.demo_connect {
                Err(AppError::NotFound)
            } else {
                let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
                crate::woo::handle_rehearse(&request, &q, &state.db, &state.config.app_url, &state.config.owner_emails)
                    .map(Response::from_data)
            }
        }

        (Method::Post, "/connect/woo/callback") => {
            crate::woo::handle_callback(&mut request, &state.db).map(|_| Response::from_data(Vec::new()))
        }

        // One-click connection for the two carts that host an approval
        // screen of their own. Same shape as the Woo flow: send the owner to
        // their platform, the platform sends them back, the credential lands
        // in site_connections -- the same row a pasted key would occupy.
        // The embedded app's /auth/* routes and the shops table are not
        // touched by any of this.
        (Method::Get, "/connect/shopify") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::platform_connect::handle_shopify_start(&request, &q, &state.db, &state.config).map(redirect)
        }

        (Method::Get, "/connect/shopify/callback") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::platform_connect::handle_shopify_callback(&q, &state.db, &state.config).map(redirect)
        }

        (Method::Get, "/connect/bigcommerce") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::platform_connect::handle_bigcommerce_start(&request, &q, &state.db, &state.config).map(redirect)
        }

        (Method::Get, "/connect/bigcommerce/callback") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::platform_connect::handle_bigcommerce_callback(&q, &state.db, &state.config).map(redirect)
        }

        // ---- the WordPress plugin's connection path ----
        //
        // The plugin does the wc-auth handshake's job from inside WordPress:
        // it makes the key pair itself and posts it here, with a one-time
        // code minted when the owner opened the console screen. Served
        // alongside it: the plugin ZIP itself, so the download link can
        // never go stale.
        // ---- real-time alerts ----
        //
        // The console's heartbeat: one poll runs the linger sweep and
        // carries back everything the toast hasn't shown. Email rides the
        // same sweep -- it is the copy for an owner who isn't watching.
        (Method::Get, "/notify") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::notify::handle_poll(&request, &q, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Post, "/notify/prefs") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::notify::handle_prefs(&mut request, &q, &state.db)
                .map(Response::from_data)
        }

        (Method::Get, "/connect/woo-plugin/start") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::plugin_connect::handle_start(&request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Post, "/connect/woo-plugin") => {
            crate::plugin_connect::handle_intake(&mut request, &state.db, &state.config.app_url)
                .map(Response::from_data)
        }

        (Method::Get, "/plugin/gaugedata-connect.zip") => {
            Ok(Response::from_data(crate::plugin_connect::PLUGIN_ZIP.to_vec()).with_header(
                Header::from_bytes(&b"Content-Type"[..], &b"application/zip"[..]).unwrap(),
            ))
        }

        (Method::Get, "/connect/woo/done") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            Ok(redirect(crate::woo::done_url(&q, &state.db, &state.config.app_url)))
        }

        (Method::Post, "/connect/keys") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::woo::handle_keys(&mut request, &q, &state.db, &state.config.owner_emails)
                .map(Response::from_data)
        }

        (Method::Get, "/connect/status") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::woo::handle_status(&request, &q, &state.db).map(Response::from_data)
        }

        (Method::Post, "/connect/forget") => {
            let q = request.url().split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
            crate::woo::handle_forget(&request, &q, &state.db).map(Response::from_data)
        }

        (Method::Get, "/privacy") => Ok(html_response(PAGE_PRIVACY)),
        (Method::Get, "/terms") => Ok(html_response(PAGE_TERMS)),
        (Method::Get, "/about") => Ok(html_response(PAGE_ABOUT)),

        (Method::Get, "/seo/store.js") => {
            seo::handle_seo_graph(&request, &state.db, &state.config, &state.shopify).map(|body| {
                let mut response = Response::from_data(body);
                if let Ok(header) = Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"application/ld+json; charset=utf-8"[..],
                ) {
                    response.add_header(header);
                }
                response
            })
        }

        (Method::Get, "/app/settings") => {
            control::handle_get_settings(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Post, "/app/settings") => {
            control::handle_set_setting(&mut request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/app/alerts") => {
            control::handle_get_alerts(&request, &state.db, &state.config).map(Response::from_data)
        }

        (Method::Post, "/app/alerts/act") => {
            control::handle_alert_decision(&mut request, &state.db, &state.config, state.shopify.clone())
                .map(Response::from_data)
        }

        (Method::Get, "/app/audit") => {
            control::handle_get_audit(&request, &state.db, &state.config).map(Response::from_data)
        }

        (Method::Post, "/app/actions") => actions::handle_app_action(
            &mut request,
            &state.db,
            &state.config,
            state.shopify.clone(),
        )
        .map(Response::from_data),

        (Method::Get, "/app/products") => {
            products::handle_app_products(&request, &state.db, &state.config, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/app/installed") => {
            telemetry::handle_app_installed(&request, &state.db, &state.config)
                .map(Response::from_data)
        }

        (Method::Get, "/auth/install") => {
            let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            oauth::handle_install(query, &state.config).map(redirect)
        }

        (Method::Get, "/auth/callback") => {
            let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            // `host` is Shopify's base64-encoded admin context identifier --
            // present whenever install was initiated from an embedded
            // context, and required for App Bridge to initialize correctly
            // once the merchant lands back in the app. Extracted as a raw,
            // still-percent-encoded substring (not run through
            // `parse_query`'s decoding) since it's being passed straight
            // through into another query string, not consumed directly --
            // decoding then re-embedding without re-encoding would risk
            // producing a malformed URL if the value contains `+`/`/`/`=`.
            oauth::handle_callback(query, &state.config, &state.db, &state.shopify)
                // Land the merchant in the app *inside* their admin, not on
                // the bare dashboard URL (where App Bridge can't initialize).
                .map(|shop| redirect(oauth::embedded_app_url(&state.config, &shop.shop_domain)))
        }

        // The single URI Shopify's compliance subscription points at; the
        // three paths below stay so older registrations keep working.
        (Method::Post, "/webhooks/compliance") => {
            webhooks::handle_compliance_webhook(&mut request, &state.config, &state.db)
                .map(Response::from_data)
        }

        (Method::Post, "/webhooks/customers/data_request") => webhooks::handle_webhook_request(
            &mut request,
            webhooks::CUSTOMERS_DATA_REQUEST,
            &state.config,
            &state.db,
        )
        .map(Response::from_data),

        (Method::Post, "/webhooks/customers/redact") => webhooks::handle_webhook_request(
            &mut request,
            webhooks::CUSTOMERS_REDACT,
            &state.config,
            &state.db,
        )
        .map(Response::from_data),

        (Method::Post, "/webhooks/shop/redact") => webhooks::handle_webhook_request(
            &mut request,
            webhooks::SHOP_REDACT,
            &state.config,
            &state.db,
        )
        .map(Response::from_data),

        (Method::Post, "/app/billing/subscribe") => {
            billing::handle_app_subscribe(&mut request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/app/billing") => {
            billing::handle_app_billing(&mut request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Post, "/app/billing/cancel") => {
            billing::handle_app_billing_cancel(&mut request, &state.config, &state.db, &state.shopify)
                .map(Response::from_data)
        }

        (Method::Get, "/billing/confirm") => {
            let query = request.url().split_once('?').map(|(_, q)| q).unwrap_or("");
            billing::handle_confirm(query, &state.config)
        }

        (Method::Post, "/webhooks/app/uninstalled") => webhooks::handle_webhook_request(
            &mut request,
            webhooks::APP_UNINSTALLED,
            &state.config,
            &state.db,
        )
        .map(Response::from_data),

        (Method::Post, "/webhooks/app_subscriptions/update") => {
            billing::handle_subscription_update_webhook(&mut request, &state.config, &state.db)
                .map(Response::from_data)
        }

        (Method::Post, "/webhooks/products/update") => {
            product_sync::handle_products_update_webhook(&mut request, &state.config, &state.db)
                .map(Response::from_data)
        }

        _ => Err(AppError::NotFound),
    };

    let mut response = apply_cors(
        result.unwrap_or_else(AppError::into_response),
        origin.as_deref(),
    );
    // Required for the embedded dashboard: Shopify Admin only iframes apps
    // whose responses allow it. Harmless on pure API responses.
    if let Ok(header) = Header::from_bytes(
        &b"Content-Security-Policy"[..],
        &b"frame-ancestors https://admin.shopify.com https://*.myshopify.com"[..],
    ) {
        response.add_header(header);
    }
    let _ = request.respond(response);
}

/// Browsers reject a wildcard `Access-Control-Allow-Origin: *` on any
/// credentialed request (`fetch` with `credentials: 'include'`), even though
/// nothing else about the response is wrong. App Bridge's global `fetch`
/// wrapper sends exactly this kind of credentialed request when it proxies
/// calls from the embedded dashboard, so the browser was silently discarding
/// perfectly valid responses and reporting "CORS Missing Allow Origin" --
/// the wildcard has to become the exact requesting origin instead. Requests
/// with no `Origin` header at all (curl, simulate_traffic.rs, the storefront
/// hydrator) aren't subject to this and keep the permissive wildcard.
fn apply_cors<R: std::io::Read>(mut response: Response<R>, origin: Option<&str>) -> Response<R> {
    match origin {
        Some(origin) => {
            if let Ok(header) =
                Header::from_bytes(&b"Access-Control-Allow-Origin"[..], origin.as_bytes())
            {
                response.add_header(header);
            }
            if let Ok(header) =
                Header::from_bytes(&b"Access-Control-Allow-Credentials"[..], &b"true"[..])
            {
                response.add_header(header);
            }
            if let Ok(header) = Header::from_bytes(&b"Vary"[..], &b"Origin"[..]) {
                response.add_header(header);
            }
        }
        None => {
            if let Ok(header) = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]) {
                response.add_header(header);
            }
        }
    }
    response
}

/// The tracker is fetched by every page of a customer's shop, so it is served
/// cacheable -- an hour is long enough to matter and short enough that a fix
/// reaches every shop the same day.
fn js_response(js: &str) -> Response<Cursor<Vec<u8>>> {
    let mut r = Response::from_data(js.as_bytes().to_vec());
    r.add_header(
        tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/javascript; charset=utf-8"[..])
            .unwrap(),
    );
    r.add_header(
        tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=3600"[..]).unwrap(),
    );
    r
}

/// A PNG, cached for a day. The mark does not change between deploys, and a
/// tab icon re-fetched on every page load is the sort of waste nobody
/// notices until the bill.
fn icon(bytes: &'static [u8]) -> Response<Cursor<Vec<u8>>> {
    let mut r = Response::from_data(bytes.to_vec());
    r.add_header(
        tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
    );
    r.add_header(
        tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..]).unwrap(),
    );
    r
}

fn svg(bytes: &'static [u8]) -> Response<Cursor<Vec<u8>>> {
    let mut r = Response::from_data(bytes.to_vec());
    r.add_header(
        tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"image/svg+xml"[..]).unwrap(),
    );
    r.add_header(
        tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..]).unwrap(),
    );
    r
}

fn video(bytes: &'static [u8]) -> Response<Cursor<Vec<u8>>> {
    let mut r = Response::from_data(bytes.to_vec());
    r.add_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"video/mp4"[..]).unwrap());
    r.add_header(
        tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..]).unwrap(),
    );
    r
}

/// Fetches `target` and hands the bytes straight back, keeping the upstream's
/// Content-Type and Cache-Control so the dashboard's own nginx caching rules
/// (immutable hashed assets, no-cache HTML) still apply through the proxy.
/// A dead upstream becomes a 502 rather than a panic -- this runs on every
/// embedded page load, so it has to fail safely.
fn proxy_get(target: &str) -> Response<Cursor<Vec<u8>>> {
    let client = reqwest::blocking::Client::new();
    match client.get(target).send() {
        Ok(upstream) => {
            let status = upstream.status().as_u16();
            let content_type = upstream
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/octet-stream")
                .to_string();
            let cache_control = upstream
                .headers()
                .get(reqwest::header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let bytes = upstream.bytes().map(|b| b.to_vec()).unwrap_or_default();
            let mut resp = Response::from_data(bytes).with_status_code(status);
            if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()) {
                resp.add_header(h);
            }
            if let Some(cc) = cache_control {
                if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], cc.as_bytes()) {
                    resp.add_header(h);
                }
            }
            resp
        }
        Err(_) => Response::from_string("dashboard unreachable").with_status_code(502),
    }
}

fn html_response(html: &str) -> Response<Cursor<Vec<u8>>> {
    let mut resp = Response::from_string(html.to_string());
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]) {
        resp.add_header(h);
    }
    resp
}

const PAGE_WAITLIST: &str = r#"<!doctype html><html><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>GaugeData — waitlist</title><style>body{font-family:-apple-system,sans-serif;background:#14141f;color:#fff;display:flex;min-height:100vh;align-items:center;justify-content:center;margin:0}form{text-align:center}h1{letter-spacing:.06em;color:#4f6bb3}h1 span{color:#aa68ab}input{padding:12px 14px;border-radius:6px;border:none;font-size:16px;width:280px;button{background:#7e14ff}}</style></head><body><form onsubmit="return go(event)"><h1>GAUGE<span>DATA</span></h1><p>Get the launch link:</p><input id=email type=email required><button style="padding:12px 18px;border:none;border-radius:6px;background:#7e14ff;color:#fff;font-weight:700">Join</button><div id=msg></div></form><script>async function go(e){e.preventDefault();const r=await fetch('/waitlist',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({email:document.getElementById('email').value})});document.getElementById('msg').textContent=r.ok?'You are on the list.':'Try again.';return false}</script></body></html>"#;

const PAGE_APP: &str = include_str!("pages/app.html");

/// The mark, the same bytes the marketing site serves.
///
/// Baked into the binary rather than read from disk: the daemon ships as one
/// file, and an icon that goes missing because a directory wasn't copied is a
/// broken-looking tab on every page.
const LOGO_SVG: &[u8] = include_bytes!("assets/gaugedata-logo.svg");
const ICON_32: &[u8] = include_bytes!("assets/favicon-32.png");
const ICON_APPLE: &[u8] = include_bytes!("assets/apple-touch-icon.png");

const PAGE_SCAN: &str = include_str!("pages/scan.html");
const PAGE_PLANS: &str = include_str!("pages/plans.html");
const PAGE_PRICING: &str = include_str!("pages/pricing.html");
const PAGE_REVIEW: &str = include_str!("pages/review.html");
const REVIEW_VIDEO: &[u8] = include_bytes!("pages/media/app_review_flow.mp4");

const PAGE_PRIVACY: &str = r#"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Privacy Policy — GaugeData</title><style>body{font-family:-apple-system,'Segoe UI',sans-serif;color:#1f2330;line-height:1.65;max-width:760px;margin:0 auto;padding:40px 24px 72px}h1{font-size:28px}h2{font-size:19px;margin:32px 0 10px}p{margin:12px 0}ul{padding-left:22px}li{margin:8px 0}.u{color:#5b6070;font-size:14px}code{background:#f2f2f5;padding:1px 5px;border-radius:4px;font-size:13px}a{color:#4f6bb3}</style></head><body>
<h1>GaugeData Privacy Policy</h1><p class=u>Last updated: September 3, 2026</p>
<p>GaugeData ("the app") provides real-time store performance insights and search visibility tools for Shopify merchants. This policy explains what information the app collects, how it is used, how long it is kept, and how it is removed.</p>
<h2>What we collect</h2>
<p><b>Store connection information.</b> When you install GaugeData, we store your shop's domain and a secure access credential that lets the app communicate with Shopify on your behalf. This credential is limited to the permissions the app actually needs to operate — it is not used to read your product, customer, or order records.</p>
<p><b>Store performance signals.</b> GaugeData records lightweight, event-level signals from your storefront — for example, that a page was viewed, an item was added to a cart, or a checkout was started — so the dashboard can show real-time activity and speed health. Each signal also carries a small amount of technical context: the page path or search term involved, the general device type and browser family (for example "Mobile · Safari"), the traffic source category (search, social, link, or direct), and a random per-browser identifier the storefront generates so the dashboard can count distinct visitors rather than raw clicks. <b>GaugeData does not record or store visitors' IP addresses</b>, and these signals do not include names, email addresses, physical addresses, or payment details.</p>
<p><b>Billing records.</b> If you subscribe to a paid plan, we store your subscription status and usage totals so charges can be calculated and reported to Shopify's Billing API.</p>
<h2>What we do not collect</h2>
<p>GaugeData does not collect or store customer-identifying information (names, emails, phone numbers, addresses, order contents) or visitors' IP addresses. The app has no need for this data to do its job, so it never asks for it. The random per-browser identifier described above is not linked to any personal information and cannot be used to contact or identify a shopper.</p>
<h2>How long we keep it</h2>
<p>Store connection information and performance signals are kept for as long as the app remains installed on your store, so the dashboard can show meaningful trends. When you uninstall GaugeData, Shopify notifies us automatically, and all data associated with your store — connection credentials, performance signals, and billing records — is permanently deleted from our systems.</p>
<h2>Your rights and Shopify's mandatory privacy webhooks</h2>
<p>GaugeData implements all three of Shopify's mandatory GDPR webhooks:</p>
<ul>
<li><b><code>customers/data_request</code></b> — Because GaugeData never stores customer-identifying data, there is no customer-level record to return; the request is acknowledged and logged.</li>
<li><b><code>customers/redact</code></b> — For the same reason, there is no customer-level record to erase; the request is acknowledged and logged.</li>
<li><b><code>shop/redact</code></b> — When a store's data must be erased (on uninstall, or on Shopify's redaction schedule), GaugeData permanently deletes every record tied to that store, including connection credentials and all recorded performance signals.</li>
</ul>
<h2>Questions</h2>
<p>If you have questions about this policy or how GaugeData handles your store's data, contact us at <a href="mailto:support@gaugedata.app">support@gaugedata.app</a>.</p>
</body></html>"#;

const PAGE_ABOUT: &str = r##"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>GaugeData — Make your store search-relevant again</title><meta name=description content="A live-pulse dashboard and visibility engine for online stores. Check any store free — see what search engines and AI assistants can and can't read."><link rel="icon" type="image/png" sizes="32x32" href="/favicon-32.png"><link rel="preconnect" href="https://fonts.googleapis.com"><link rel="preconnect" href="https://fonts.gstatic.com" crossorigin><link href="https://fonts.googleapis.com/css2?family=Montserrat:wght@600;700;800&family=Open+Sans:wght@400;500;600&display=swap" rel="stylesheet"><style>
  :root { --blue:#4f6bb3; --purple:#aa68ab; --green:#1f9d55; --pink:#ff004f; --gray:#6d7175; --ink:#1f2330; --muted:#5b6070; --line:#e6e7ec; --bg:#ffffff; --bg-soft:#f6f6f8; }
  * { box-sizing:border-box; margin:0; }
  html { scroll-behavior:smooth; }
  body { font-family:'Open Sans',-apple-system,'Segoe UI',sans-serif; color:var(--ink); background:var(--bg); line-height:1.62; -webkit-font-smoothing:antialiased; }
  h1,h2,h3 { font-family:'Montserrat',sans-serif; line-height:1.2; letter-spacing:-0.01em; text-wrap:balance; }
  a { color:var(--blue); }
  .wrap { max-width:960px; margin:0 auto; padding:0 24px; }
  header { position:sticky; top:0; z-index:10; background:rgba(255,255,255,0.92); backdrop-filter:blur(8px); border-bottom:1px solid var(--line); }
  .bar { display:flex; align-items:center; justify-content:space-between; padding:16px 24px; max-width:960px; margin:0 auto; }
  .bar svg { height:34px; width:auto; display:block; }
  .btn { display:inline-block; background:var(--blue); color:#fff; font-weight:700; font-family:'Montserrat',sans-serif; font-size:15px; padding:11px 20px; border-radius:9px; border:none; cursor:pointer; text-decoration:none; white-space:nowrap; }
  .btn:hover { filter:brightness(1.06); }
  .hero { padding:76px 0 60px; text-align:center; }
  .hero h1 { font-size:44px; font-weight:800; max-width:760px; margin:0 auto; }
  .hero .sub { font-size:19px; color:var(--muted); margin:22px auto 34px; max-width:560px; text-wrap:pretty; }
  form.signup { display:flex; gap:10px; justify-content:center; flex-wrap:wrap; }
  form.signup input { padding:13px 15px; font-size:16px; border:1px solid var(--line); border-radius:9px; width:320px; max-width:100%; font-family:inherit; }
  form.signup input:focus { outline:2px solid var(--blue); outline-offset:1px; }
  .formnote { margin-top:12px; font-size:14px; color:var(--muted); }
  section.block { padding:60px 0; border-top:1px solid var(--line); }
  .kicker { font-family:'Montserrat',sans-serif; font-weight:700; font-size:12px; letter-spacing:0.12em; text-transform:uppercase; }
  section.block h2 { font-size:30px; font-weight:700; margin:10px 0 14px; }
  section.block p.lead { font-size:18px; color:var(--muted); max-width:620px; text-wrap:pretty; }
  .cards { display:grid; grid-template-columns:repeat(auto-fit,minmax(250px,1fr)); gap:18px; margin-top:32px; }
  .card { background:var(--bg-soft); border-radius:14px; padding:24px; }
  .card .tag { display:inline-block; height:5px; width:40px; border-radius:3px; margin-bottom:14px; }
  .card h3 { font-size:18px; font-weight:700; margin-bottom:8px; }
  .card p { font-size:15px; color:var(--muted); }
  ul.diff { list-style:none; padding:0; margin:28px 0 0; display:grid; gap:14px; }
  ul.diff li { display:flex; gap:12px; font-size:16px; }
  ul.diff li::before { content:""; flex:0 0 auto; width:9px; height:9px; border-radius:50%; margin-top:9px; background:var(--purple); }
  .feat { margin-top:36px; display:grid; gap:32px; }
  .feat .grp h3 { font-size:14px; font-family:'Montserrat',sans-serif; font-weight:700; letter-spacing:0.03em; text-transform:uppercase; margin-bottom:14px; padding-bottom:9px; border-bottom:2px solid var(--line); }
  .feat ul { list-style:none; padding:0; margin:0; display:grid; gap:10px; }
  .feat li { display:flex; gap:11px; font-size:15.5px; color:var(--ink); line-height:1.5; }
  .feat li::before { content:""; flex:0 0 auto; width:7px; height:7px; border-radius:50%; margin-top:8px; background:var(--bullet,var(--gray)); }
  table.pricing { width:100%; border-collapse:collapse; margin-top:28px; }
  table.pricing td { padding:18px 0; border-bottom:1px solid var(--line); vertical-align:top; }
  table.pricing tr:last-child td { border-bottom:none; }
  table.pricing .plan { font-family:'Montserrat',sans-serif; font-weight:700; font-size:17px; }
  table.pricing .desc { color:var(--muted); font-size:14px; margin-top:3px; }
  table.pricing .price { text-align:right; font-family:'Montserrat',sans-serif; font-weight:800; font-size:22px; white-space:nowrap; }
  table.pricing .price small { display:block; font-weight:600; font-size:12px; color:var(--muted); }
  .pricenote { margin-top:18px; font-size:14px; color:var(--muted); }
  .cta { text-align:center; background:var(--bg-soft); border-radius:18px; padding:48px 24px; margin-top:8px; }
  .cta h2 { font-size:26px; font-weight:700; margin-bottom:18px; }
  footer { border-top:1px solid var(--line); padding:36px 0 48px; color:var(--gray); font-size:13px; text-align:center; }
  footer a { color:var(--gray); }
  /* ---- the scan, embedded ---- */
  .sum { display:grid; grid-template-columns:repeat(auto-fit,minmax(140px,1fr)); gap:14px; margin:0 0 22px; text-align:left; }
  .sum > div { background:var(--bg-soft); border-radius:12px; padding:14px 16px; }
  .sum .k { font-size:11px; font-weight:700; letter-spacing:.08em; text-transform:uppercase; color:var(--muted); }
  .sum .v { font-family:'Montserrat',sans-serif; font-size:24px; font-weight:800; margin-top:2px; }
  .finding { background:var(--bg-soft); border-radius:12px; padding:20px 22px; margin-bottom:14px; text-align:left; }
  .finding .sev { display:inline-block; font-family:'Montserrat',sans-serif; font-size:11px; font-weight:700; letter-spacing:.08em; text-transform:uppercase; padding:3px 10px; border-radius:999px; }
  .finding.costly .sev { background:#fde8e8; color:var(--pink); }
  .finding.worth .sev { background:#eef0f6; color:var(--blue); }
  .finding.ok .sev { background:#e8f6ee; color:var(--green); }
  .finding h3 { font-size:17px; margin:10px 0 6px; }
  .finding .lede { font-size:15px; color:var(--muted); }
  .finding details { margin-top:10px; }
  .finding summary { font-size:13.5px; font-weight:600; color:var(--blue); cursor:pointer; }
  .finding details p { font-size:14.5px; color:var(--muted); margin:8px 0 0; }
  .finding .src { margin-top:8px; padding-top:8px; border-top:1px dashed var(--line); font-size:12px; color:var(--gray); }
  .spin { display:inline-block; width:14px; height:14px; border:2px solid rgba(255,255,255,.35); border-top-color:#fff; border-radius:50%; animation:sp .7s linear infinite; vertical-align:-2px; margin-right:7px; }
  @keyframes sp { to { transform:rotate(360deg); } }
  .err { background:#fde8e8; border:1px solid var(--pink); color:var(--pink); border-radius:10px; padding:14px 16px; font-weight:500; text-align:left; }
  #out { margin-top:44px; text-align:left; }
  @media (max-width:640px) { .hero { padding:48px 0 40px; } .hero h1 { font-size:31px; } .hero .sub { font-size:17px; max-width:none; } section.block h2 { font-size:24px; } }
</style></head><body>
<header><div class=bar>
  <svg viewBox="0 0 370.8 68.02" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="GaugeData"><g fill="#4f6bb3"><path d="M29.84,55.27c-8.87,0-16.06-2.77-21.36-8.24C3.18,41.57.5,35.08.5,27.75s2.69-13.78,7.98-19.15C13.78,3.23,20.71.51,29.07.51c4.53,0,8.8.85,12.69,2.53,3.88,1.67,7.73,4.26,11.45,7.69l.39.36-5.35,5.11-.35-.33c-2.79-2.7-5.85-4.8-9.1-6.24-3.23-1.43-6.6-2.16-10.02-2.16s-6.83.92-10.19,2.74c-3.36,1.82-6.03,4.3-7.93,7.38-1.9,3.08-2.87,6.45-2.87,10.03,0,5.57,2.13,10.51,6.33,14.66,4.2,4.15,9.53,6.26,15.85,6.26,4.67,0,8.76-1.3,12.16-3.85,3.23-2.43,5.29-5.76,6.14-9.92h-15.86v-6.81h23.69v.51c-.15,8.4-2.64,15.04-7.4,19.74-4.77,4.69-11.11,7.07-18.87,7.07h0Z"/><path d="M78.32,55.27c-5.53,0-10.32-2.06-14.25-6.14-3.92-4.07-5.92-8.99-5.92-14.63s2-10.54,5.95-14.56,8.84-6.06,14.53-6.06c5.28,0,9.83,2.01,13.54,5.97v-4.99h6.67v39.15h-6.67v-4.85c-4.04,4.05-8.69,6.11-13.85,6.11ZM78.7,20.48c-3.83,0-7.11,1.42-9.75,4.22-2.65,2.81-3.99,6.17-3.99,9.98s1.37,7.17,4.06,9.98c2.69,2.8,5.96,4.22,9.72,4.22s6.97-1.36,9.66-4.05c2.69-2.69,4.05-6.09,4.05-10.11s-1.34-7.44-3.99-10.15c-2.64-2.71-5.93-4.08-9.76-4.08h0Z"/><path d="M116.09,54.99c-2.84,0-5.45-.74-7.76-2.21-2.31-1.47-4.07-3.52-5.23-6.1-1.14-2.55-1.72-6.49-1.72-11.72V14.86h6.74v18.7c0,4.14.19,6.98.58,8.45.38,1.45.94,2.69,1.67,3.68.71.97,1.63,1.71,2.74,2.18,1.12.48,2.51.73,4.14.73s3.22-.41,4.78-1.21,2.92-1.93,4.03-3.36c1.12-1.43,1.9-2.97,2.33-4.58.43-1.63.65-4.98.65-9.95v-14.64h6.81v39.15h-6.81v-4.93c-3.68,3.92-8.03,5.91-12.94,5.91h0Z"/><path d="M159.25,67.52c-10.12,0-16.96-4.35-20.34-12.92l-.27-.68h7.19l.14.26c2.6,4.66,7,7.02,13.07,7.02,2.8,0,5.34-.55,7.55-1.63,2.18-1.07,3.72-2.5,4.6-4.25.82-1.64,1.27-4.15,1.34-7.47-1.68,1.65-3.66,2.96-5.88,3.89-2.62,1.09-5.37,1.65-8.17,1.65-5.62,0-10.39-1.96-14.18-5.82s-5.69-8.48-5.64-13.72c-.05-5.47,1.96-10.22,5.96-14.11,4-3.88,8.81-5.85,14.31-5.85,5.12,0,9.7,1.96,13.61,5.84v-4.86h6.81v29.69c0,5.07-.45,8.9-1.32,11.37-.89,2.49-2.25,4.63-4.04,6.35-1.79,1.72-3.97,3.04-6.48,3.93-2.49.88-5.27,1.32-8.25,1.32h-.01ZM159.39,20.48c-3.95,0-7.3,1.37-9.97,4.09-2.67,2.71-4.02,5.91-4.02,9.48s1.29,6.65,3.84,9.13,5.87,3.74,9.87,3.74,7.31-1.24,9.84-3.67c2.52-2.43,3.8-5.6,3.8-9.41s-1.3-7.08-3.87-9.58c-2.58-2.51-5.77-3.78-9.49-3.78h0Z"/><path d="M201.57,55.27c-5.86,0-10.76-2.04-14.57-6.07-3.81-4.02-5.74-8.93-5.74-14.59s1.94-10.58,5.77-14.62c3.84-4.05,8.66-6.11,14.33-6.11s10.47,1.95,14.29,5.78c3.81,3.83,5.81,9.14,5.96,15.78v.51h-33.42c.31,3.81,1.67,6.92,4.05,9.26,2.48,2.44,5.48,3.67,8.92,3.67,5.89,0,10.45-2.95,13.56-8.77l.23-.43,5.79,2.98-.24.45c-2.22,4.12-4.9,7.2-7.94,9.18-3.05,1.98-6.75,2.99-10.98,2.99h0ZM214.03,29.84c-.73-2.84-2.22-5.1-4.42-6.73-2.38-1.75-5.15-2.63-8.24-2.63-6.14,0-10.18,3.06-12.33,9.36h25,0Z"/></g><g fill="#aa68ab"><path d="M225.45,54.02V2.88h10.91c7.14,0,12.46.54,15.83,1.59,3.38,1.07,6.35,2.77,8.81,5.07,2.46,2.3,4.38,5.14,5.71,8.46,1.32,3.3,1.99,7.21,1.99,11.6s-1.04,8.63-3.1,12.52c-2.06,3.91-4.9,6.9-8.44,8.9-3.53,1.99-8.65,3-15.22,3h-16.49,0ZM236.57,48.27c5.99,0,10.38-.3,13.05-.9,2.63-.58,4.96-1.75,6.94-3.48,1.98-1.73,3.51-3.87,4.55-6.35,1.04-2.49,1.57-5.38,1.57-8.61s-.61-6.23-1.81-8.95c-1.19-2.71-2.92-4.97-5.13-6.72s-4.85-2.96-7.85-3.57c-3.05-.62-7.61-.93-13.55-.93h-3.06v39.5h5.3,0Z"/><path d="M290.59,55.28c-5.56,0-10.33-2.01-14.15-5.98-3.82-3.96-5.76-8.76-5.76-14.24s1.95-10.26,5.8-14.18c3.85-3.92,8.53-5.91,13.9-5.91,5.72,0,10.5,2.28,14.23,6.79v-5.82h5.68v38.08h-5.68v-5.52c-4.11,4.5-8.83,6.78-14.03,6.78h.01ZM290.69,20.57c-3.96,0-7.35,1.46-10.08,4.35-2.74,2.89-4.12,6.36-4.12,10.31s1.41,7.41,4.19,10.3c2.77,2.89,6.14,4.35,10.01,4.35s7.24-1.41,10.02-4.18c2.78-2.78,4.18-6.32,4.18-10.54s-1.39-7.57-4.12-10.37c-2.73-2.8-6.12-4.21-10.08-4.21h0Z"/><path d="M325.53,55.28c-2.23,0-3.9-.57-4.97-1.69-1.07-1.11-1.61-2.85-1.61-5.16v-27.43h-6.56v-5.05h6.56V1.62h5.82v14.32h7.54v5.05h-7.54v26.66c0,1.58.27,1.82.28,1.83.08.06.49.26,2.22.26h3.36v4.97l-.42.07c-1.97.33-3.55.5-4.69.5h.01Z"/><path d="M350.59,55.28c-5.56,0-10.33-2.01-14.15-5.98-3.82-3.96-5.76-8.76-5.76-14.24s1.95-10.26,5.8-14.18c3.85-3.92,8.53-5.91,13.9-5.91,5.72,0,10.5,2.28,14.23,6.79v-5.82h5.68v38.08h-5.68v-5.52c-4.11,4.5-8.83,6.78-14.03,6.78h.01ZM350.7,20.57c-3.96,0-7.35,1.46-10.08,4.35-2.74,2.89-4.12,6.36-4.12,10.31s1.41,7.41,4.19,10.3c2.77,2.89,6.14,4.35,10.01,4.35s7.24-1.41,10.02-4.18c2.78-2.78,4.18-6.32,4.18-10.54s-1.39-7.57-4.12-10.37c-2.73-2.8-6.12-4.21-10.08-4.21h0Z"/></g><g fill="#ff004f"><path d="M165.5,33.23h-10.07c-.06-.24-.16-.47-.35-.66s-.42-.29-.66-.35v-9.7h-.66s0,9.7,0,9.7c-.24.06-.47.16-.66.35s-.29.42-.35.66h-10.08s0,.66,0,.66h10.08c.06.24.16.47.35.66s.42.29.66.35v9.7s.66,0,.66,0v-9.7c.24-.06.47-.16.66-.35s.29-.42.35-.66h10.07s0-.66,0-.66Z"/><path d="M305.8,29.17h-10.07c-.06-.24-.16-.47-.35-.66s-.42-.29-.66-.35v-9.7h-.66s0,9.7,0,9.7c-.24.06-.47.16-.66.35s-.29.42-.35.66h-10.08s0,.66,0,.66h10.08c.06.24.16.47.35.66s.42.29.66.35v9.7s.66,0,.66,0v-9.7c.24-.06.47-.16.66-.35s.29-.42.35-.66h10.07s0-.66,0-.66Z"/></g><g fill="none" stroke="#ff004f" stroke-miterlimit="10"><circle cx="154.09" cy="33.56" r="5.77"/><circle cx="294.39" cy="29.51" r="5.77"/></g></svg>
  <a class=btn href="#scan">Check a store</a>
</div></header>
<div class=wrap>
<section class=hero id=scan>
  <h1><span style="color:var(--blue)">Make your store</span> <span style="color:var(--purple)">search-relevant again.</span></h1>
  <p class=sub>Search engines and AI assistants only recommend stores they can read. GaugeData reads your store the way they do, shows you what's missing — and fixes it, while showing you who's on your store right now.</p>
  <form class=signup id=f>
    <input id=u type=text inputmode=url autocomplete=url placeholder="yourstore.com" aria-label="Your web address" required>
    <button class=btn id=go type=submit>Check my store</button>
  </form>
  <p class=formnote>Free. No account, nothing to install, and we never ask for a password.</p>
  <div id=out></div>
</section>

<section class=block>
  <div class=kicker>Why this exists</div>
  <h2>Two gaps, one tool.</h2>
  <p class=lead>Every analytics app reports on yesterday. And most stores are half-legible to the new internet. GaugeData is the bridge — live on one side, found on the other.</p>
  <ul class=diff>
    <li><b>Analytics tells you after the sale is lost.</b>&nbsp;When someone is reading the same product page for five minutes, that is the moment a sale is won or lost — and the store owner is usually looking at last week's chart.</li>
    <li><b>Stores are invisible to the new internet.</b>&nbsp;No structured markup, no machine-readable catalogue, AI crawlers locked out by robots.txt. Your best product doesn't exist if the assistant can't read it.</li>
  </ul>
</section>

<section class=block>
  <div class=kicker>The thing nobody else does</div>
  <h2 style="color:var(--purple)">Put a page on sale while the shopper is still on it.</h2>
  <p class=lead style="color:var(--ink)"><b>Live Discount is the headline act.</b> When someone is parked on a product page, hesitating, you don't get a report about it tomorrow — you get an alert right now, and one click sends a real coupon to that shopper's screen before they leave.</p>
  <ul class=diff>
    <li><b>The banner appears while they're looking.</b> A discount bar drops in on the page they're reading — not an email that lands after they've gone.</li>
    <li><b>It's a real coupon.</b> Generated in your store's own checkout — WooCommerce, Shopify, or BigCommerce — so it works at the register, not just in a demo.</li>
    <li><b>Scout spots the moment.</b> "Someone's been on 'Jacket' for 5 minutes" — the suggestion, the target, and the send, all in the same breath.</li>
    <li><b>Other apps show you the recording of the sale you lost.</b> GaugeData hands you the extinguisher while the fire's still small.</li>
  </ul>
</section>

<section class=block>
  <div class=kicker>What it does</div>
  <h2>A look inside.</h2>
  <div class=cards>
    <div class=card><span class=tag style=background:var(--blue)></span><h3>Live Activity</h3><p>Watch shoppers arrive, search, add to cart, and check out in real time — colour-coded, per visitor.</p></div>
    <div class=card><span class=tag style=background:var(--purple)></span><h3>Live Scout</h3><p>Watches the shoppers on your store this minute and suggests a play when one is worth running: "Someone's been on 'Jacket' for 5 minutes."</p></div>
    <div class=card><span class=tag style=background:var(--green)></span><h3>Live Discount</h3><p>One click turns that suggestion into a real coupon at checkout, targeted at that shopper's moment of hesitation.</p></div>
    <div class=card><span class=tag style=background:var(--blue)></span><h3>Visibility findings</h3><p>We read your store the way a search engine does, then list what's missing — most serious first, in plain English.</p></div>
    <div class=card><span class=tag style=background:var(--purple)></span><h3>The AI-readiness layer</h3><p>llms.txt, catalog.json, structured data, and IndexNow re-crawl asks — so assistants can quote your store and engines can show rich results.</p></div>
    <div class=card><span class=tag style=background:var(--green)></span><h3>Alerts</h3><p>A toast in the console and an email the moment someone lingers on a product page.</p></div>
  </div>
</section>

<section class=block>
  <div class=kicker>What we deliberately don't do</div>
  <h2>Privacy-first by architecture.</h2>
  <p class=lead>No customer names. No emails. No addresses. No order contents. No visitor IP addresses. Ever.</p>
  <div class=feat>
    <div class=grp>
      <h3>The rules</h3>
      <ul>
        <li style="--bullet:var(--blue)">The tracker is one line of script, under 5KB.</li>
        <li style="--bullet:var(--blue)">Visitors are counted with a random per-browser ID that can't be linked to a person.</li>
        <li style="--bullet:var(--blue)">Events roll up into daily totals — <b>what happened is kept, who it was never is.</b></li>
        <li style="--bullet:var(--blue)">It's in the <a href=/privacy>Privacy Policy</a> in plain English, because it's architecture, not just policy.</li>
      </ul>
    </div>
  </div>
</section>

<section class=block>
  <div class=kicker>Works with your store</div>
  <h2>One line, any platform.</h2>
  <p class=lead>One line of code on any platform — or one-click connect for Shopify, WooCommerce (including a free WordPress plugin), and BigCommerce. Setup is minutes, not a weekend.</p>
  <table class=pricing>
    <tr><td><span class=plan>Free scan</span><div class=desc>Check any store's visibility, no account</div></td><td class=price>$0</td></tr>
    <tr><td><span class=plan>Single</span><div class=desc>One store, everything included</div></td><td class=price>$39/mo</td></tr>
    <tr><td><span class=plan>Several</span><div class=desc>Up to 5 stores</div></td><td class=price>$79/mo</td></tr>
    <tr><td><span class=plan>Agency</span><div class=desc>Up to 25 stores, one login</div></td><td class=price>$199/mo</td></tr>
  </table>
  <p class=pricenote>Every rung has every feature — you're only choosing how many stores. 3-day free trial, cancel any time.</p>
</section>

<section class=block>
  <div class=cta>
    <h2>Two minutes, zero risk.</h2>
    <p style="color:var(--muted);max-width:520px;margin:0 auto 20px">Put any store address in the box at the top — yours, a client's, a competitor's — and see what the internet can and can't read.</p>
    <a class=btn href="#scan">Check a store free</a>
  </div>
</section>

<footer>GaugeData &copy; 2026<br><a href=/plans>Plans</a> &middot; <a href=/privacy>Privacy</a> &middot; <a href=/terms>Terms</a> &middot; <a href=/app>Sign in</a> &middot; support@gaugedata.app</footer>
</div>
<script>
(function(){
  var f=document.getElementById('f'),u=document.getElementById('u'),
      go=document.getElementById('go'),out=document.getElementById('out');
  var esc=function(s){return String(s).replace(/[&<>"]/g,function(c){
    return {'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]})};
  f.addEventListener('submit',function(e){
    e.preventDefault();
    var site=u.value.trim(); if(!site) return;
    go.disabled=true; go.innerHTML='<span class="spin"></span>Reading your store…';
    out.innerHTML='';
    fetch('/scan?url='+encodeURIComponent(site))
      .then(function(r){ return r.text().then(function(t){
        if(!r.ok) throw new Error(t||'We couldn\u2019t reach that site.');
        return JSON.parse(t); }); })
      .then(render)
      .catch(function(err){
        out.innerHTML='<div class="err">'+esc(err.message||'Something went wrong.')+
          ' Check the address and try again — it needs to be a store that\u2019s live on the web.</div>';
      })
      .finally(function(){ go.disabled=false; go.textContent='Check my store'; });
  });
  function render(d){
    var costly=d.findings.filter(function(x){return x.severity==='costly'}).length,
        worth=d.findings.filter(function(x){return x.severity==='worth'}).length,
        issues=costly+worth;
    var h='<div class="sum">'+
      '<div><div class="k">Store software</div><div class="v" style="font-size:17px">'+esc(d.platform)+'</div></div>'+
      '<div><div class="k">Products read</div><div class="v">'+d.products+'</div></div>'+
      '<div><div class="k">Needs fixing</div><div class="v" style="color:'+(issues?'var(--pink)':'var(--green)')+'">'+issues+'</div></div>'+
      '</div>';
    d.findings.forEach(function(x){
      h+='<div class="finding '+esc(x.severity)+'">'+
        '<span class="sev">'+esc(x.tag)+'</span>'+
        '<h3>'+esc(x.headline)+'</h3>'+
        '<p class="lede">'+esc(x.lede)+'</p>'+
        '<details><summary>Why this matters</summary><p>'+esc(x.detail)+'</p>'+
        '<div class="src"><b>Found on</b> '+esc(x.source)+'</div></details></div>';
    });
    h+='<div class="cta" style="margin-top:26px"><h2 style="font-size:22px">'+(issues?'Want these fixed?':'Want to keep it that way?')+'</h2>'+
      '<p style="color:var(--muted);max-width:520px;margin:0 auto 18px">'+(issues
        ?'One line pasted into your site and we handle all of it — then keep watching, because prices change and themes break things.'
        :'Nothing is wrong today. One line pasted into your site keeps it that way, and shows you who\u2019s on the store while it does.')+'</p>'+
      '<a class=btn href=/plans>See the plans</a></div>';
    out.innerHTML=h;
  }
})();
</script></body></html>"##;

const PAGE_TERMS: &str = r#"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Terms of Service — GaugeData</title><style>body{font-family:-apple-system,'Segoe UI',sans-serif;color:#1f2330;line-height:1.65;max-width:760px;margin:0 auto;padding:40px 24px 72px}h1{font-size:28px}h2{font-size:19px;margin:32px 0 10px}p{margin:12px 0}ul{padding-left:22px}li{margin:8px 0}.u{color:#5b6070;font-size:14px}a{color:#4f6bb3}</style></head><body>
<h1>GaugeData Terms of Service</h1><p class=u>Last updated: September 14, 2026</p>
<p>These terms govern your use of GaugeData ("the app"), a service that provides real-time store performance insights and search visibility tools for online stores. By installing the app, connecting a store, or creating an account, you agree to these terms.</p>
<h2>The service</h2>
<p>GaugeData connects to your store, records lightweight performance signals from your storefront, and presents them to you as live activity, reports, and search-visibility findings. We may improve or change the service over time; if a change is material, we will tell you in the app or by email.</p>
<h2>Your account and your store</h2>
<ul>
<li>You are responsible for keeping your account credentials and API connection keys confidential.</li>
<li>You confirm you own or are authorized to connect any store you point at GaugeData.</li>
<li>You are responsible for the content and lawful operation of your own store; GaugeData is a measurement and visibility tool, not a party to your sales.</li>
</ul>
<h2>Acceptable use</h2>
<p>You agree not to use GaugeData to track stores you do not control, to reverse or overload our scanning and crawling systems, to resell the service without an agreement, or to violate any applicable law or the rights of any person. We may suspend accounts that do.</p>
<h2>Plans, billing, and cancellation</h2>
<p>Paid plans are billed in advance on a monthly basis through our payment processor, and plan limits (such as monthly events or connected stores) are described on the plans page. You may cancel at any time; cancellation stops future charges and the service remains active through the period already paid. Except where required by law, fees already paid are not refunded.</p>
<h2>Data and privacy</h2>
<p>Our handling of your store's data — and what we deliberately do not collect — is described in the <a href="/privacy">Privacy Policy</a>, which is part of these terms.</p>
<h2>Availability</h2>
<p>We work to keep GaugeData available and accurate, but the service is provided "as is" without warranties of any kind, and we do not guarantee uninterrupted operation. We are not liable for indirect, incidental, or consequential damages, or for lost profits or revenue, arising from your use of the service. Our total liability under these terms is limited to what you paid us in the twelve months before the claim.</p>
<h2>Termination</h2>
<p>You may stop using GaugeData at any time by cancelling your subscription or uninstalling the app; when you do, we delete your store's data as described in the Privacy Policy. We may terminate or suspend access for breach of these terms or non-payment.</p>
<h2>Changes to these terms</h2>
<p>We may update these terms as the service evolves. The date above changes when they do, and continued use after an update means you accept the revised terms.</p>
<h2>Contact</h2>
<p>Questions about these terms: <a href="mailto:support@gaugedata.app">support@gaugedata.app</a>.</p>
</body></html>"#;

const PAGE_LANDING: &str = r#"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>GaugeData — your store, live. And found.</title><meta name=description content="See your shoppers live, fix problems with one click, and get found by the new internet. One install, nothing to set up."><style>*{margin:0;box-sizing:border-box}body{font-family:-apple-system,'Segoe UI',sans-serif;background:#14141f;color:#fff;line-height:1.6}h1,h2{letter-spacing:.05em}section{max-width:880px;margin:0 auto;padding:72px 24px}.hero{text-align:center;padding-top:110px}h1{font-size:44px}h1 span{color:#7e14ff}.tag{color:#bdb9d6;font-size:20px;margin:16px 0 32px}form input{padding:14px;border-radius:8px;border:none;font-size:16px;width:300px}form button{padding:14px 22px;border-radius:8px;border:none;background:#7e14ff;color:#fff;font-weight:800;font-size:16px;cursor:pointer}#msg{margin-top:10px;color:#a6f0c6}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:20px}.card{background:#1e1e30;border-radius:12px;padding:26px}.card b{display:block;margin-bottom:8px;font-size:17px}.bar{height:4px;width:44px;background:#47bfff;border-radius:2px;margin-bottom:14px}.p{color:#bdb9d6}table{width:100%;border-collapse:collapse}td{padding:12px 0;border-bottom:1px solid #2a2a42}.price{font-size:26px;font-weight:800}footer{color:#7c7896;text-align:center;padding:40px;font-size:13px}</style></head><body>
<section class=hero><h1>GAUGE<span>DATA</span></h1><p class=tag>Your store, live. And found.</p>
<form onsubmit="return go(event)"><input id=email type=email required placeholder="you@yourstore.com"><button>Get the launch link</button><div id=msg></div></form></section>
<section><h2>See it. Act on it.</h2><p class=p style="margin:10px 0 26px">Every analytics app shows you recordings after the sale is lost. GaugeData is a live pulse — and it hands you the extinguisher.</p>
<div class=grid>
<div class=card><div class=bar></div><b>See shoppers live</b><span class=p>Watch people arrive, search, add to cart, and check out — color-coded, as it happens.</span></div>
<div class=card><div class=bar style=background:#ac6fcf></div><b>One-click fixes</b><span class=p>"Views are up, carts are empty — run a 48-hour sale?" One click. Done.</span></div>
<div class=card><div class=bar style=background:#1f9d55></div><b>Get found everywhere</b><span class=p>Search engines and smart assistants only mention stores they can read. We make yours fully readable — automatically, without touching your theme.</span></div>
</div></section>
<section><h2>Plain-English weekly report</h2><p class=p style="margin:10px 0 26px">One sentence your partner can read over your shoulder. Every number behind it, exportable to PDF or CSV — and available in 8 languages from day one.</p></section>
<section><h2>Pricing</h2><table style="margin-top:20px">
<tr><td><b>Starter</b><div class=p>1,000 events/mo</div></td><td class=price>$19/mo</td></tr>
<tr><td><b>Growth</b><div class=p>10,000 events/mo + AI actions</div></td><td class=price>$39/mo</td></tr>
<tr><td><b>Pro</b><div class=p>50,000 events/mo, everything</div></td><td class=price>$79/mo</td></tr>
</table></section>
<footer>GaugeData &copy; 2026 — Launching soon on the Shopify App Store<br><a href="/privacy" style="color:inherit">Privacy</a> &middot; <a href="/terms" style="color:inherit">Terms</a> &middot; <a href="mailto:support@gaugedata.app" style="color:inherit">support@gaugedata.app</a></footer>
<script>async function go(e){e.preventDefault();const r=await fetch('/waitlist',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({email:document.getElementById('email').value})});document.getElementById('msg').textContent=r.ok?'You are on the list — see you at launch.':'Please try again.';return false}</script></body></html>"#;

fn redirect(location: String) -> Response<Cursor<Vec<u8>>> {
    let mut response = Response::from_string("").with_status_code(302);
    if let Ok(header) = Header::from_bytes(&b"Location"[..], location.as_bytes()) {
        response.add_header(header);
    }
    response
}
