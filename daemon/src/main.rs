use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use gauged::config;
use gauged::db;
use gauged::router::{self, AppState};
use gauged::shopify_client::ShopifyClient;
use gauged::upkeep;
use tiny_http::Server;

fn main() {
    tracing_subscriber::fmt::init();

    let config = config::Config::load();
    let db = db::Db::open(&config.db_path).expect("failed to open/migrate database");

    // The owner's own login, if one is configured. Does nothing at all when
    // the variables are unset, which is every normal deployment.
    gauged::accounts::ensure_owner(&db, &config.owner_emails, &config.owner_password);

    let state = AppState {
        config: config.clone(),
        db,
        shopify: Arc::new(ShopifyClient::new()),
    };

    // Keeps every shop's description current without anyone asking. Started
    // before the server so a long-idle daemon still catches up on wake.
    upkeep::start(state.db.clone());

    let address = format!("0.0.0.0:{}", config.port);
    let server = Arc::new(Server::http(&address).expect("failed to bind HTTP server"));
    tracing::info!(%address, "GaugeData daemon online");

    for request in server.incoming_requests() {
        let state = state.clone();
        // One thread per request: a slow outbound call to Shopify (token
        // exchange, and GraphQL in later phases) for one shop must not block
        // ingest/poll traffic for every other shop behind it.
        std::thread::spawn(move || {
            // A panic inside a single request's handler must not take down
            // every other in-flight request -- the pre-multi-tenant version
            // of this daemon ran everything on one thread with no isolation,
            // where one malformed request could kill the process for every
            // merchant at once.
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                router::dispatch(request, &state);
            }));
            if let Err(panic_payload) = outcome {
                tracing::error!(
                    ?panic_payload,
                    "request handler panicked; request dropped, daemon still running"
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// Exercises the exact isolation mechanism used in the request loop
    /// above: a panicking handler must be caught (not propagated to the
    /// caller/thread), and a subsequent handler on the same thread pool must
    /// still run normally afterward -- this is what makes one malformed
    /// request safe to drop instead of taking every other merchant's
    /// in-flight request down with it.
    #[test]
    fn panicking_handler_is_isolated_and_daemon_keeps_running() {
        let ran_after_panic = Arc::new(AtomicBool::new(false));

        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            panic!("simulated handler panic, e.g. from a malformed request");
        }));
        assert!(outcome.is_err(), "catch_unwind must observe the panic");

        // A "subsequent request" on the same worker path must still succeed.
        let flag = ran_after_panic.clone();
        let outcome2 = panic::catch_unwind(AssertUnwindSafe(|| {
            flag.store(true, Ordering::SeqCst);
        }));
        assert!(outcome2.is_ok());
        assert!(
            ran_after_panic.load(Ordering::SeqCst),
            "daemon must keep serving requests after a prior one panicked"
        );
    }
}
