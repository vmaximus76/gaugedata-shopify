//! Local traffic simulator for visual testing, per the request: "fire mock
//! user browser actions against our development store endpoints... simulate
//! concurrent sessions and page navigation so we can watch the dashboard
//! update in real time."
//!
//! What it actually hits: this daemon's own real ingest endpoint (`POST /`),
//! authenticated with a shop's real tracking token -- not the live Shopify
//! storefront pages themselves. Two reasons:
//!   1. There's no theme app extension installed in the dev store yet to
//!      fire telemetry from real page loads, so hitting the storefront
//!      wouldn't generate any events to observe.
//!   2. The embedded dashboard's cards currently read from a local mock
//!      hook (`useMockDashboardData`), not this daemon at all -- so even
//!      real ingested events won't move anything on screen until that's
//!      swapped back to `useGaugeData`. This tool is for exercising and
//!      watching the real backend pipeline (ingest -> `events` table ->
//!      `GET /app/telemetry`) independent of that UI wiring.
//!
//! Usage: cargo run --bin simulate_traffic [-- --shop <domain>] [--sessions N] [--duration-secs N]

use std::env;
use std::time::Duration;

use gauged::config::Config;
use gauged::db::Db;

const EVENT_KINDS: &[&str] = &[
    "PAGE_VIEW:/collections/all",
    "PAGE_VIEW:/products/winter-boots",
    "CART_ADD:SKU_90210",
    "CHECKOUT_START:CART_4471",
];

fn parse_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let sessions: usize = parse_arg(&args, "--sessions")
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let duration_secs: u64 = parse_arg(&args, "--duration-secs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let shop_domain = parse_arg(&args, "--shop");

    let config = Config::load();
    let db = Db::open(&config.db_path).expect("failed to open database -- run this from daemon/ with the same DB_PATH as the running daemon");

    let shop = match shop_domain {
        Some(domain) => db
            .find_shop_by_domain(&domain)
            .expect("db lookup failed")
            .unwrap_or_else(|| panic!("no installed shop found for {domain} -- install the app on that store first")),
        None => db
            .first_active_shop()
            .expect("db lookup failed")
            .expect("no installed shop found -- pass --shop <domain>, or install the app on a dev store first"),
    };

    let ingest_url = format!("http://127.0.0.1:{}/", config.port);
    println!(
        "Simulating {sessions} concurrent sessions against {ingest_url} for shop {} over {duration_secs}s",
        shop.shop_domain
    );

    let handles: Vec<_> = (0..sessions)
        .map(|session_id| {
            let ingest_url = ingest_url.clone();
            let token = shop.tracking_token.clone();
            std::thread::spawn(move || run_session(session_id, &ingest_url, &token, duration_secs))
        })
        .collect();

    for handle in handles {
        let _ = handle.join();
    }

    println!("Done.");
}

fn run_session(session_id: usize, ingest_url: &str, token: &str, duration_secs: u64) {
    let client = reqwest::blocking::Client::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(duration_secs);
    let mut sent = 0u32;

    while std::time::Instant::now() < deadline {
        let kind =
            EVENT_KINDS[pseudo_random(sent as u64 + session_id as u64 * 97) % EVENT_KINDS.len()];
        let mut payload = [0u8; 40];
        let bytes = kind.as_bytes();
        let len = bytes.len().min(40);
        payload[..len].copy_from_slice(&bytes[..len]);

        let result = client
            .post(ingest_url)
            .header("X-Gauge-Shop-Token", token)
            .body(payload.to_vec())
            .send();

        match result {
            Ok(resp) if resp.status().is_success() => sent += 1,
            Ok(resp) => eprintln!("session {session_id}: ingest returned {}", resp.status()),
            Err(e) => eprintln!("session {session_id}: request failed: {e}"),
        }

        // Loosely simulates a shopper browsing between actions rather than
        // hammering the endpoint as fast as possible.
        std::thread::sleep(Duration::from_millis(
            400 + (pseudo_random(sent as u64) % 800) as u64,
        ));
    }

    println!("session {session_id}: sent {sent} events");
}

/// A small deterministic mixer, not a real RNG -- this only needs to vary
/// which event kind/delay is picked between iterations, not be
/// cryptographically unpredictable.
fn pseudo_random(seed: u64) -> usize {
    let x = seed.wrapping_mul(2654435761).wrapping_add(0x9E3779B9);
    ((x >> 16) & 0xFFFF) as usize
}
