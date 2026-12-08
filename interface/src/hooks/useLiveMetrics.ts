import { useEffect, useRef, useState } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';
import { t, detectLocale } from '../i18n';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

// How often the dashboard asks the daemon for the latest activity.
const POLL_MS = 2000;
// Real page-speed (median of storefront PERF samples) changes slowly and
// comes from /app/summary -- refresh it every Nth poll, not every 2s.
const SPEED_REFRESH_EVERY = 15;
// An event counts as a "shopper right now" signal for this long after it lands.
const SHOPPER_WINDOW_MS = 60_000;
const MAX_BROADCASTS = 60;
// Rolling response-time samples kept for the header sparkline.
const SPEED_HISTORY_LEN = 40;
// The live activity strip: 30 buckets x 2 min = the last hour.
const STRIP_BUCKETS = 30;
const STRIP_BUCKET_MS = 2 * 60_000;

export interface Broadcast {
  id: string;
  time: string;
  /** Short plain-language action, e.g. "Added to cart". */
  message: string;
  /** The specific thing — page path, product id, search term. */
  detail: string;
  /** Raw kind token (PAGE_VIEW / CART_ADD / CHECKOUT_START / CHECKOUT_ERROR / SEARCH …). */
  kind: string;
  visitor: string;
  source: string;
  device: string;
  browser: string;
  at: number;
}

interface RawEvent {
  id: number;
  payload: string;
  receivedAt: number;
  kind?: string;
  detail?: string;
  visitor?: string | null;
  source?: string | null;
  device?: string | null;
  browser?: string | null;
}

export interface DashboardMetrics {
  /** Smoothed round-trip time to the store's data, in ms. */
  storeSpeedMs: number;
  /** Recent response-time samples, oldest first — for the header trend line. */
  speedHistory: number[];
  /** Recent checkout-success % samples, oldest first. */
  successHistory: number[];
  /** Average response time so far today, in ms. */
  todaySpeedAvgMs: number;
  /** Shoppers active in the last minute (visit-clustered). */
  liveShoppers: number;
  /** % of checkout attempts that failed in the recent window; 0 when none. */
  checkoutErrorRate: number;
  /** Distinct visitors so far today. */
  todayVisitors: number;
  /** Add-to-carts so far today. */
  todayCartAdds: number;
  /** Checkouts started so far today. */
  todayCheckouts: number;
  /** Checkout problems so far today. */
  todayProblems: number;
  /** Today's checkout problems, newest first, with their packed detail. */
  todayProblemList: { id: string; at: number; detail: string }[];
  /** Event count per 2-minute bucket over the last hour, oldest first. */
  activityStrip: number[];
  broadcasts: Broadcast[];
  /** live = activity flowing; waiting = no events yet; preview = not in Admin. */
  mode: 'live' | 'waiting' | 'preview';
}

const EMPTY: DashboardMetrics = {
  storeSpeedMs: 0,
  speedHistory: [],
  successHistory: [],
  todaySpeedAvgMs: 0,
  liveShoppers: 0,
  checkoutErrorRate: 0,
  todayVisitors: 0,
  todayCartAdds: 0,
  todayCheckouts: 0,
  todayProblems: 0,
  todayProblemList: [],
  activityStrip: new Array(STRIP_BUCKETS).fill(0),
  broadcasts: [],
  mode: 'waiting',
};

interface SeenEvent {
  id: string;
  at: number;
  kind: string;
  vid: string;
  detail: string;
}

const ACTION_KEY: Record<string, string> = {
  PAGE_VIEW: 'actViewed',
  CART_ADD: 'actAddedToCart',
  CHECKOUT_START: 'actStartedCheckout',
  CHECKOUT_ERROR: 'actCheckoutProblem',
  SEARCH: 'actSearched',
  COLLECT: 'actBrowsedCollection',
  ORDER_PLACED: 'actOrderPlaced',
  DISCOUNT_CREATED: 'actDiscountLive',
  DISCOUNT_ENDED: 'actDiscountEnded',
};

/** Fallback parse for the packed payload when the server didn't send the
 *  broken-out fields (older daemon). */
const fallbackParse = (raw: string): { kind: string; detail: string } => {
  let segs = raw.split('|');
  if (segs.length > 1 && !segs[0].includes(':')) segs = segs.slice(1);
  if (segs.length > 1 && !segs[segs.length - 1].includes(':')) segs = segs.slice(0, -1);
  const [kind, detail] = segs.join('|').split(/:(.*)/s);
  return { kind: kind || 'EVENT', detail: detail || '' };
};

const actionLabel = (kind: string): string => {
  if (ACTION_KEY[kind]) return t(ACTION_KEY[kind] as never);
  // Unmapped kind: "SOME_EVENT" -> "Some event" (never a bare lowercase token
  // sitting next to the properly-cased labels).
  const words = (kind || 'Activity').replaceAll('_', ' ').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
};

const formatTime = (ms: number) =>
  new Date(ms).toLocaleTimeString(detectLocale(), { hour: 'numeric', minute: '2-digit' });

const startOfToday = () => {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

/**
 * The dashboard's live data source: polls the store's recent activity and
 * derives everything the header and feed show. All plain-language — no
 * technical framing leaks to the merchant.
 */
export const useLiveMetrics = (): DashboardMetrics => {
  const [metrics, setMetrics] = useState<DashboardMetrics>(EMPTY);

  const seen = useRef<SeenEvent[]>([]);
  const rttEma = useRef<number | null>(null);
  // Real storefront page-load speed (median ms), from /app/summary.
  const perfSpeed = useRef<number>(0);
  const perfSpeedToday = useRef<number>(0);
  const pollCount = useRef<number>(0);
  const speedHistory = useRef<number[]>([]);
  const successHistory = useRef<number[]>([]);
  const todaySpeedSamples = useRef<{ sum: number; n: number }>({ sum: 0, n: 0 });
  const broadcasts = useRef<Broadcast[]>([]);
  const mode = useRef<'live' | 'waiting' | 'preview'>('waiting');

  useEffect(() => {
    let isActive = true;
    let isFetching = false;

    const poll = async () => {
      if (!isActive || isFetching) return;
      isFetching = true;

      try {
        const startedAt = performance.now();
        const response = await authenticatedFetch(`${DAEMON_URL}/app/events?limit=200`, {
          cache: 'no-store',
        });
        // Kept only as a fallback for the gauge's big number until the first
        // real PERF sample lands -- no longer drawn in the sparkline.
        const rtt = performance.now() - startedAt;
        rttEma.current = rttEma.current === null ? rtt : rttEma.current * 0.8 + rtt * 0.2;

        // Real page-load speed comes from the daemon's summary (median of
        // storefront PERF samples). Refresh it on the first poll, then every
        // Nth -- it barely moves between shopper visits.
        pollCount.current += 1;
        if (pollCount.current === 1 || pollCount.current % SPEED_REFRESH_EVERY === 0) {
          try {
            const sres = await authenticatedFetch(`${DAEMON_URL}/app/summary`, { cache: 'no-store' });
            if (sres.ok) {
              const s = (await sres.json()) as { speedMs?: number; speedTodayMs?: number };
              if (typeof s.speedMs === 'number' && s.speedMs > 0) {
                perfSpeed.current = s.speedMs;
                speedHistory.current = [...speedHistory.current, s.speedMs].slice(-SPEED_HISTORY_LEN);
              }
              if (typeof s.speedTodayMs === 'number' && s.speedTodayMs > 0) {
                perfSpeedToday.current = s.speedTodayMs;
              }
            }
          } catch {
            /* keep last known */
          }
        }

        if (response.status === 401) {
          mode.current = 'preview';
        } else if (response.status === 404) {
          mode.current = 'waiting';
        } else if (response.ok) {
          const events: RawEvent[] = await response.json();

          if (events.length > 0) {
            mode.current = 'live';
            const byId = new Map(seen.current.map((e) => [e.id, e]));
            for (const e of events) {
              const fb = e.kind === undefined ? fallbackParse(e.payload) : { kind: e.kind, detail: e.detail ?? '' };
              byId.set(String(e.id), {
                id: String(e.id),
                at: e.receivedAt,
                kind: fb.kind,
                detail: fb.detail,
                vid: e.visitor ?? (e.payload.includes('|') ? e.payload.split('|')[0] : ''),
              });
            }
            seen.current = [...byId.values()].sort((a, b) => b.at - a.at).slice(0, 400);

            broadcasts.current = events.slice(0, MAX_BROADCASTS).map((e) => {
              const fb = e.kind === undefined ? fallbackParse(e.payload) : { kind: e.kind, detail: e.detail ?? '' };
              return {
                id: String(e.id),
                time: formatTime(e.receivedAt),
                message: actionLabel(fb.kind),
                detail: fb.detail,
                kind: fb.kind,
                visitor: e.visitor ?? '',
                source: e.source ?? '',
                device: e.device ?? '',
                browser: e.browser ?? '',
                at: e.receivedAt,
              };
            });
          }
        }
      } catch {
        /* keep whatever we have; never an error wall */
      } finally {
        isFetching = false;
      }

      if (!isActive) return;

      const now = Date.now();
      const recent = seen.current
        .filter((e) => e.at >= now - SHOPPER_WINDOW_MS)
        .sort((a, b) => a.at - b.at);

      // Cluster events into visit-like bursts so the count reflects people.
      const vids = new Set(recent.filter((e) => e.vid).map((e) => e.vid));
      let shoppers = vids.size;
      if (shoppers === 0) {
        let prevAt = 0;
        for (const e of recent) {
          if (e.at - prevAt > 30_000) shoppers += 1;
          prevAt = e.at;
        }
        if (recent.length > 0 && shoppers === 0) shoppers = 1;
      }

      const checkoutEvents = recent.filter((e) => e.kind.startsWith('CHECKOUT'));
      const checkoutErrors = recent.filter((e) => e.kind === 'CHECKOUT_ERROR');
      const errorRate =
        checkoutEvents.length === 0 ? 0 : (checkoutErrors.length / checkoutEvents.length) * 100;
      successHistory.current = [...successHistory.current, Math.round(100 - errorRate)].slice(
        -SPEED_HISTORY_LEN,
      );

      // Today's totals.
      const dayStart = startOfToday();
      const today = seen.current.filter((e) => e.at >= dayStart);
      const todayVisitors =
        new Set(today.filter((e) => e.vid).map((e) => e.vid)).size ||
        today.filter((e) => e.kind === 'PAGE_VIEW').length;
      const todayCartAdds = today.filter((e) => e.kind === 'CART_ADD').length;
      const todayCheckouts = today.filter((e) => e.kind === 'CHECKOUT_START').length;
      const todayProblemEvents = today.filter((e) => e.kind === 'CHECKOUT_ERROR');
      const todayProblems = todayProblemEvents.length;

      // Activity strip: events per 2-min bucket across the last hour.
      const strip = new Array(STRIP_BUCKETS).fill(0);
      const stripStart = now - STRIP_BUCKETS * STRIP_BUCKET_MS;
      for (const e of seen.current) {
        if (e.at < stripStart) continue;
        const idx = Math.min(STRIP_BUCKETS - 1, Math.floor((e.at - stripStart) / STRIP_BUCKET_MS));
        if (idx >= 0) strip[idx] += 1;
      }

      const t = todaySpeedSamples.current;

      setMetrics({
        storeSpeedMs:
          perfSpeed.current > 0
            ? perfSpeed.current
            : rttEma.current === null
              ? 0
              : Math.round(rttEma.current),
        speedHistory: [...speedHistory.current],
        successHistory: [...successHistory.current],
        todaySpeedAvgMs:
          perfSpeedToday.current > 0
            ? perfSpeedToday.current
            : t.n === 0
              ? 0
              : Math.round(t.sum / t.n),
        liveShoppers: shoppers,
        checkoutErrorRate: Math.round(errorRate),
        todayVisitors,
        todayCartAdds,
        todayCheckouts,
        todayProblems,
        todayProblemList: todayProblemEvents.map((e) => ({ id: e.id, at: e.at, detail: e.detail })),
        activityStrip: strip,
        broadcasts: [...broadcasts.current],
        mode: mode.current,
      });
    };

    poll();
    const interval = setInterval(poll, POLL_MS);
    return () => {
      isActive = false;
      clearInterval(interval);
    };
  }, []);

  return metrics;
};
