#!/usr/bin/env node
/**
 * Demo traffic for GaugeData — makes a quiet dev store look like a busy few
 * minutes so screenshots and screen recordings aren't a graveyard.
 *
 *   node scripts/demo-traffic.js
 *
 * It fetches the store's own tracking token and fires the same events the
 * real storefront tracker sends (page views, searches, cart adds, one
 * checkout, page-speed samples) from ~7 fake visitors over ~2.5 minutes,
 * then exits. Nothing is written to Shopify — these are storefront signals
 * only, exactly like normal browsing traffic. No sales are fabricated.
 *
 * Tweak SHOP / VISITORS / RUN_MS / PRODUCTS below for your store.
 */

const SHOP = process.env.GD_SHOP || 'gaugedata-dev.myshopify.com';
const ENDPOINT = (process.env.GD_ENDPOINT || 'https://api.gaugedata.app').replace(/\/+$/, '');
const VISITORS = Number(process.env.GD_VISITORS || 7);
const RUN_MS = Number(process.env.GD_RUN_MS || 150_000); // ~2.5 min

// Use your store's real product / collection handles so the feed reads true.
const PRODUCTS = [
  'the-collection-snowboard',
  'the-compare-at-price-snowboard',
  'the-collection-snowboard-hydrogen',
  'the-collection-snowboard-liquid',
  'the-multi-managed-snowboard',
  'the-videographer-snowboard',
];
const COLLECTIONS = ['all', 'snowboards', 'featured'];
const SEARCHES = ['snowboard', 'hydrogen', 'gift', 'sale', 'winter', 'bindings'];
const SOURCES = ['di', 'se', 'se', 'so', 'li']; // weighted toward search

const rnd = (a) => a[Math.floor(Math.random() * a.length)];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const jitter = (base) => base + Math.floor(Math.random() * base);

let token = null;
let sent = 0;

async function send(vid, kind) {
  if (!token) return;
  try {
    await fetch(ENDPOINT + '/', {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain', 'X-Gauge-Shop-Token': token },
      body: `${vid}|${kind}`.slice(0, 240),
    });
    sent++;
  } catch {
    /* ignore */
  }
}

async function visitor(n) {
  const vid = 'demo' + Math.random().toString(36).slice(2, 6);
  const src = rnd(SOURCES);
  await wait(Math.random() * 6_000); // staggered arrivals

  const pages = 2 + Math.floor(Math.random() * 5);
  let carted = false;
  for (let i = 0; i < pages && Date.now() < deadline; i++) {
    const roll = Math.random();
    if (i === 0) {
      await send(vid, `PAGE_VIEW:/|${src}`);
    } else if (roll < 0.25) {
      const q = rnd(SEARCHES);
      await send(vid, `PAGE_VIEW:search|${src}`);
      await send(vid, `SEARCH:${q}`);
    } else if (roll < 0.5) {
      const c = rnd(COLLECTIONS);
      await send(vid, `PAGE_VIEW:collections/${c}|${src}`);
      await send(vid, `COLLECT:${c}`);
    } else {
      const p = rnd(PRODUCTS);
      await send(vid, `PAGE_VIEW:products/${p}|${src}`);
      if (!carted && Math.random() < 0.4) {
        carted = true;
        const price = (Math.random() * 400 + 120).toFixed(2);
        await send(vid, `CART_ADD:$${price} 1 item ${p.replace(/-/g, ' ')}`);
      }
    }
    // a realistic page-load sample with every view
    await send(vid, `PERF:${900 + Math.floor(Math.random() * 1800)}`);
    await wait(jitter(6_000));
  }

  // ~1 in 7 visitors starts checkout; of those, most complete.
  if (carted && Math.random() < 0.35 && Date.now() < deadline) {
    await send(vid, `PAGE_VIEW:checkouts|${src}`);
    await send(vid, 'CHECKOUT_START');
    await wait(jitter(4_000));
    if (Math.random() < 0.8) {
      const price = (Math.random() * 400 + 120).toFixed(2);
      await send(vid, `ORDER_PLACED:$${price} 1 item ${rnd(PRODUCTS).replace(/-/g, ' ')}`);
    } else {
      await send(vid, 'CHECKOUT_ERROR');
    }
  }
}

let deadline;

(async () => {
  process.stdout.write(`Fetching tracking token for ${SHOP}… `);
  try {
    const res = await fetch(`${ENDPOINT}/storefront/config?shop=${encodeURIComponent(SHOP)}`);
    token = (await res.json()).token;
  } catch {
    /* handled below */
  }
  if (!token) {
    console.error('\nCouldn\'t get a token. Is the app installed on this store and the daemon up?');
    process.exit(1);
  }
  console.log('ok');
  console.log(`Sending demo traffic from ${VISITORS} visitors for ~${Math.round(RUN_MS / 1000)}s.`);
  console.log('Open the Now screen and hit record. Ctrl-C to stop early.\n');

  deadline = Date.now() + RUN_MS;
  const runners = [];
  for (let i = 0; i < VISITORS; i++) {
    runners.push(
      (async () => {
        // each visitor loops a couple times so the store stays "live"
        while (Date.now() < deadline) await visitor(i);
      })(),
    );
  }
  const tick = setInterval(() => process.stdout.write(`\r  ${sent} events sent…   `), 1000);
  await Promise.all(runners);
  clearInterval(tick);
  console.log(`\nDone — ${sent} events. The numbers will settle back down over the next 15 minutes.`);
})();
