#!/usr/bin/env node
/**
 * Fake shoppers, real pipeline.
 *
 * Fills a store's live board, feed, tiles and week with believable traffic so
 * the whole console can be looked at without waiting for real visitors.
 *
 * Nothing here is baked into the product. It talks to the same public ingest
 * endpoint the pasted line talks to (`POST /t`), so every row it makes is a
 * real row, made the real way. Delete this file and the app is unchanged.
 *
 *   node scripts/mock-traffic.js --key <site key> [--base https://app.gaugedata.pro]
 *                               [--visitors 12] [--days 7]
 *
 * The site key is the one in your pasted line, or from the console.
 */

const args = Object.fromEntries(
  process.argv.slice(2).join(' ').split('--').filter(Boolean)
    .map(s => s.trim().split(/\s+/)).map(([k, ...v]) => [k, v.join(' ') || true]),
);

const KEY = args.key;
const BASE = (args.base || 'http://localhost:8080').replace(/\/$/, '');
const VISITORS = parseInt(args.visitors || '12', 10);
const DAYS = parseInt(args.days || '7', 10);

if (!KEY) {
  console.error('Need --key <site key>. Find it in your pasted line, or in the console.');
  process.exit(1);
}

// A small store's worth of pages. Believable rather than impressive: most
// people look at one or two things and leave.
const PAGES = [
  ['/', 'Home'],
  ['/shop', 'All products'],
  ['/product/tallboy-button', 'Tallboy Button'],
  ['/product/standard-button', 'Standard Button'],
  ['/product/mini-button', 'Mini Button'],
  ['/product/gloss-black', 'Gloss Black Button'],
  ['/about', 'About us'],
  ['/cart', 'Your basket'],
];
const SOURCES = ['search', 'search', 'search', 'social', 'link', 'direct'];
const DEVICES = ['iPhone', 'iPhone', 'Android', 'Mac', 'Windows', 'iPad'];

const pick = a => a[Math.floor(Math.random() * a.length)];
const id = () => Math.random().toString(36).slice(2, 10);

/**
 * Post one event, and don't give up on a deploy.
 *
 * A 502 or 503 means the container is restarting -- which happens every time
 * the app is deployed, and is exactly when someone is most likely to be
 * running this. Waiting a moment and trying again is the right answer; dying
 * halfway through and leaving a half-filled store is not.
 */
async function send(body, attempt = 0) {
  let r;
  try {
    r = await fetch(`${BASE}/t`, {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain' },
      body: JSON.stringify(body),
    });
  } catch (e) {
    if (attempt < 5) {
      await new Promise(res => setTimeout(res, 2000 * (attempt + 1)));
      return send(body, attempt + 1);
    }
    throw new Error(`couldn't reach ${BASE} — is the address right?`);
  }

  if (r.ok) return;

  if ((r.status === 502 || r.status === 503 || r.status === 504) && attempt < 5) {
    if (attempt === 0) console.log('  store is restarting (a deploy, probably) — waiting…');
    await new Promise(res => setTimeout(res, 3000 * (attempt + 1)));
    return send(body, attempt + 1);
  }

  if (r.status === 404) {
    throw new Error(`that site key isn't known to ${BASE} — check it against the line in your console`);
  }
  throw new Error(`ingest said ${r.status}`);
}

/** One visitor's session: a few pages, sometimes a basket. */
async function session({ live }) {
  const visitor = id();
  const source = pick(SOURCES);
  const device = pick(DEVICES);
  const depth = 1 + Math.floor(Math.random() * 4);

  let first = true;
  for (let i = 0; i < depth; i++) {
    const [path, title] = pick(PAGES);
    await send({
      k: KEY, v: visitor, e: 'view', p: path, t: title,
      s: first ? source : '', d: device,
    });
    first = false;
    if (live) await new Promise(r => setTimeout(r, 250 + Math.random() * 600));
  }

  // Roughly one in four puts something in a basket. Anything higher would
  // flatter the store and make the numbers useless to look at.
  if (Math.random() < 0.25) {
    await send({ k: KEY, v: visitor, e: 'cart', p: '/cart', t: 'Your basket', s: '', d: device });
  }
  return depth;
}

(async () => {
  // Check the key first. The ingest answers 200 to everything on purpose --
  // it must never leak which keys exist -- so a wrong key would look like
  // success and produce nothing, which is indistinguishable from a broken
  // app. /live says plainly whether a store is known.
  const probe = await fetch(`${BASE}/live?key=${encodeURIComponent(KEY)}`).catch(() => null);
  if (!probe) {
    console.error(`Couldn't reach ${BASE}. Is that the right address?`);
    process.exit(1);
  }
  if (probe.status === 404) {
    console.error(`${BASE} doesn't know that site key.`);
    console.error('Copy it from the line in your console — the data-key="…" part.');
    process.exit(1);
  }
  if (!probe.ok) {
    console.error(`${BASE} answered ${probe.status} — if it's 502 the app is mid-deploy; wait a minute.`);
    process.exit(1);
  }
  const who = await probe.json().catch(() => ({}));

  console.log(`Sending to ${BASE} for ${who.site || KEY.slice(0, 6) + '…'}`);

  // A week of history first, so the tiles and the weekly line have something
  // behind them. These land as "now" -- the ingest endpoint stamps its own
  // time, which is the honest behaviour and the reason this is a demo tool
  // and not a backfill.
  let rows = 0;
  const backfill = Math.max(0, DAYS) * 3;
  for (let i = 0; i < backfill; i++) rows += await session({ live: false });
  console.log(`  ${backfill} past sessions (${rows} page views)`);

  // Then a handful arriving now, spread out, so the live board actually moves
  // while you watch it.
  console.log(`  ${VISITORS} arriving now — leave the console open`);
  for (let i = 0; i < VISITORS; i++) {
    session({ live: true }).catch(e => console.error('  ', e.message));
    await new Promise(r => setTimeout(r, 700 + Math.random() * 1500));
  }

  console.log('Done. Anyone still "on the store" drops off after three quiet minutes.');
})().catch(e => { console.error(e.message); process.exit(1); });
