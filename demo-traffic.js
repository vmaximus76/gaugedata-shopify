#!/usr/bin/env node
/**
 * Demo traffic for GaugeData: keeps a quiet dev store looking like a normal,
 * busy-ish shop so screenshots and screen recordings aren't a graveyard.
 *
 *   node demo-traffic.js            # loops until you press Ctrl-C
 *   GD_RUN_MS=600000 node demo-traffic.js   # or stop by itself after 10 min
 *
 * It fetches the store's own tracking token and fires the same events the
 * real storefront tracker sends (page views, searches, collection views,
 * cart adds, checkouts, page-speed samples). New visitors arrive all the
 * time and the crowd swells and thins in slow waves, so the Live Visitors
 * gauge moves instead of sitting flat. Nothing is written to Shopify.
 *
 * Completed orders are NOT faked: revenue and order numbers in a listing
 * screenshot should come from real test orders. Set GD_FAKE_ORDERS=1 only
 * if you really want simulated ones.
 *
 * Tweak SHOP / PEAK / PRODUCTS below for your store.
 */

const SHOP = process.env.GD_SHOP || 'gaugedata-dev.myshopify.com';
const ENDPOINT = (process.env.GD_ENDPOINT || 'https://api.gaugedata.app').replace(/\/+$/, '');
const PEAK = Number(process.env.GD_VISITORS || 9); // most visitors on the store at once
const RUN_MS = Number(process.env.GD_RUN_MS || 0); // 0 = loop until Ctrl-C
const FAKE_ORDERS = process.env.GD_FAKE_ORDERS === '1';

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
const SEARCHES = ['snowboard', 'hydrogen', 'gift', 'sale', 'winter', 'bindings', 'beginner board', 'wax'];
const SOURCES = ['di', 'se', 'se', 'se', 'so', 'so', 'li']; // weighted toward search

const rnd = (a) => a[Math.floor(Math.random() * a.length)];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const jitter = (base) => base + Math.floor(Math.random() * base);

let token = null;
let sent = 0;

// The real tracker sends pathname.slice(1, 22); mirror that so the feed reads true.
const pv = (path, src) => `PAGE_VIEW:${path.slice(0, 21)}|${src}`;

let failed = 0;
let rejection = '';
async function send(vid, kind) {
  if (!token) return;
  try {
    const res = await fetch(ENDPOINT + '/', {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain', 'X-Gauge-Shop-Token': token },
      body: `${vid}|${kind}`.slice(0, 240),
    });
    if (res.ok) {
      sent++;
    } else {
      failed++;
      if (!rejection) {
        rejection = `${res.status} ${(await res.text().catch(() => '')).slice(0, 160)}`;
        console.error(`\nThe server is rejecting events: ${rejection}`);
      }
    }
  } catch {
    failed++;
  }
}

async function visitor() {
  const vid = 'demo' + Math.random().toString(36).slice(2, 6);
  const src = rnd(SOURCES);
  const arrivesOnProduct = src === 'se' && Math.random() < 0.45; // search lands deep
  const pages = 2 + Math.floor(Math.random() * 6);
  let carted = false;
  for (let i = 0; i < pages && !stopping(); i++) {
    const roll = Math.random();
    if (i === 0 && !arrivesOnProduct) {
      await send(vid, pv('', src));
    } else if (i > 0 && roll < 0.2) {
      const q = rnd(SEARCHES);
      await send(vid, pv('search', src));
      await send(vid, `SEARCH:${q}`);
    } else if (i > 0 && roll < 0.42) {
      const c = rnd(COLLECTIONS);
      await send(vid, pv(`collections/${c}`, src));
      await send(vid, `COLLECT:${c}`);
    } else {
      const p = rnd(PRODUCTS);
      await send(vid, pv(`products/${p}`, src));
      if (!carted && Math.random() < 0.3) {
        carted = true;
        const price = (Math.random() * 400 + 120).toFixed(2);
        await send(vid, `CART_ADD:$${price} 1 item ${p.replace(/-/g, ' ')}`);
      }
    }
    await send(vid, `PERF:${900 + Math.floor(Math.random() * 1800)}`);
    await wait(8_000 + Math.random() * 27_000); // read the page for 8 to 35 s
  }

  // Some carts go on to checkout; most of those finish on Shopify's own pages.
  if (carted && Math.random() < 0.4 && !stopping()) {
    await send(vid, pv('checkouts', src));
    await send(vid, 'CHECKOUT_START');
    await wait(jitter(6_000));
    if (FAKE_ORDERS && Math.random() < 0.8) {
      const price = (Math.random() * 400 + 120).toFixed(2);
      await send(vid, `ORDER_PLACED:$${price} 1 item ${rnd(PRODUCTS).replace(/-/g, ' ')}`);
    }
  }
}

let deadline = 0;
let quit = false;
const stopping = () => quit || (deadline > 0 && Date.now() > deadline);
process.on('SIGINT', () => {
  quit = true;
  console.log('\nStopping; visitors finish their current page...');
});

(async () => {
  process.stdout.write(`Fetching tracking token for ${SHOP}... `);
  try {
    const res = await fetch(`${ENDPOINT}/storefront/config?shop=${encodeURIComponent(SHOP)}`);
    token = (await res.json()).token;
  } catch {
    /* handled below */
  }
  if (!token) {
    console.error("\nCouldn't get a token. Is the app installed on this store and the daemon up?");
    process.exit(1);
  }
  console.log('ok');
  console.log(`Demo traffic running (up to ${PEAK} visitors at once). Ctrl-C to stop.\n`);

  if (RUN_MS > 0) deadline = Date.now() + RUN_MS;
  const start = Date.now();
  let active = 0;
  const tick = setInterval(
    () => process.stdout.write(`\r  ${active} on the store, ${sent} events sent${failed ? `, ${failed} failed` : ''}   `),
    1000,
  );

  // The crowd breathes: a slow wave (about 7 minutes) between ~35% and 100% of PEAK.
  while (!stopping()) {
    const wave = 0.675 + 0.325 * Math.sin(((Date.now() - start) / 420_000) * 2 * Math.PI);
    const target = Math.max(2, Math.round(PEAK * wave));
    if (active < target) {
      active++;
      visitor().finally(() => active--);
    }
    await wait(2_000 + Math.random() * 6_000); // a new arrival every few seconds
  }
  while (active > 0) await wait(500);
  clearInterval(tick);
  console.log(`\nDone, ${sent} events. The numbers settle back down over the next 15 minutes.`);
})();
