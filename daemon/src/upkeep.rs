//! Upkeep: the part that keeps working after the merchant stops paying
//! attention.
//!
//! A shop's description is right the day it's built and wrong a month later --
//! prices change, things sell out, products come and go. Without this the
//! product is a one-off fix someone buys once and cancels; with it, it's the
//! thing quietly keeping their shop correct.
//!
//! Deliberately unhurried. It works on the stalest shop first, a few at a
//! time, with a pause between each -- every rebuild reads someone else's
//! catalogue, and being a good guest on their server matters more than being
//! quick.

use std::time::Duration;

use crate::db::Db;

/// How often to look for shops that have gone stale.
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);
/// How many to rebuild per sweep. Small on purpose: a burst of rebuilds is a
/// burst of requests against other people's shops.
const PER_SWEEP: i64 = 5;
/// Breathing room between two shops.
const BETWEEN: Duration = Duration::from_secs(3);

/// Start the loop. Best-effort throughout: a shop that's down, slow or has
/// changed platform must never stop the sweep or take the daemon with it.
pub fn start(db: Db) {
    std::thread::Builder::new()
        .name("upkeep".into())
        .spawn(move || loop {
            std::thread::sleep(SWEEP_EVERY);

            let cutoff = crate::telemetry::now_millis() - crate::graph::FRESH_FOR_MS;
            let due = match db.sites_needing_refresh(cutoff, PER_SWEEP) {
                Ok(rows) => rows,
                Err(e) => {
                    tracing::warn!(error = %e, "upkeep: could not list sites");
                    continue;
                }
            };

            for (site_id, domain) in due {
                let before = db.site_graph(site_id).ok().flatten().map(|(_, n, _)| n);

                // One shop's failure is one shop's failure.
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::graph::rebuild(&db, site_id, &domain)
                }));

                match outcome {
                    Ok(Ok(_)) => {
                        let after = db.site_graph(site_id).ok().flatten().map(|(_, n, _)| n);
                        match (before, after) {
                            // Worth noticing out loud: a catalogue that was
                            // readable and now isn't usually means something
                            // broke on their side, and that's a finding.
                            (Some(was), Some(now)) if was > 0 && now == 0 => {
                                tracing::warn!(
                                    site = %domain,
                                    was,
                                    "upkeep: catalogue stopped being readable"
                                );
                            }
                            (Some(was), Some(now)) if was != now => {
                                tracing::info!(site = %domain, was, now, "upkeep: catalogue changed");
                            }
                            _ => tracing::debug!(site = %domain, "upkeep: refreshed"),
                        }
                    }
                    Ok(Err(e)) => tracing::warn!(site = %domain, error = ?e, "upkeep: rebuild failed"),
                    Err(_) => tracing::error!(site = %domain, "upkeep: rebuild panicked"),
                }

                std::thread::sleep(BETWEEN);
            }
        })
        .expect("upkeep thread");
}
