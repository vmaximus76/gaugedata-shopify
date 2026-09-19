import { useCallback, useEffect, useState } from 'react';
import { Text, Button } from '@shopify/polaris';
import { authenticatedFetch } from '../lib/authenticatedFetch';
import { t, detectLocale } from '../i18n';
import { FeedRow, RowTime, parsePayload } from './FeedRow';
import { prettyDetail } from './ActivityFeed';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

interface HistoryEvent { id: string; payload: string; receivedAt: number; kind?: string; detail?: string }

const FILTERS = ['All', 'Page views', 'Cart adds', 'Checkouts', 'Errors', 'Searches', 'Discounts', 'Orders'] as const;
const FILTER_KEY: Record<string, string> = { All: 'filterAll', 'Page views': 'filterPageViews', 'Cart adds': 'filterCartAdds', Checkouts: 'filterCheckouts', Errors: 'filterErrors', Searches: 'filterSearches', Discounts: 'filterDiscounts', Orders: 'filterOrders' };
const kindFor = (f: string): string | null =>
  f === 'Page views' ? 'PAGE_VIEW' : f === 'Cart adds' ? 'CART_ADD'
  : f === 'Checkouts' ? 'CHECKOUT' : f === 'Errors' ? 'ERROR' : f === 'Searches' ? 'SEARCH'
  : f === 'Discounts' ? 'DISCOUNT_CREATED' : f === 'Orders' ? 'ORDER_PLACED'
  : null;
const EVENT_NAME = (kind: string): string => {
  const names: Record<string, string> = { PAGE_VIEW: t('evPageView'), CART_ADD: t('evCartAdd'), CHECKOUT_START: t('evCheckoutStart'), CHECKOUT_ERROR: t('evCheckoutError'), SEARCH: t('evSearch'), COLLECT: t('evCollect'), DISCOUNT_CREATED: t('evDiscountCreated'), DISCOUNT_ENDED: t('evDiscountCreated'), ORDER_PLACED: t('evOrderPlaced') };
  return names[kind] ?? kind.replace(/_/g, ' ').toLowerCase().replace(/^./, (c) => c.toUpperCase());
};

/** kind + tidy detail for one history row, preferring the API's broken-out
 *  fields and falling back to parsing the packed payload. */
const historyRow = (e: HistoryEvent): { kind: string; label: string; detail: string } => {
  const { kind, detail } = e.kind !== undefined ? { kind: e.kind, detail: e.detail ?? '' } : parsePayload(e.payload);
  return { kind, label: EVENT_NAME(kind), detail: prettyDetail(kind, detail) };
};
export const when = (ms: number) =>
  new Date(ms).toLocaleString(detectLocale(), { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', hour12: true });

/** Full activity history: filters, 20 rows a page, "Show older" for more. */
export function ActivityHistory() {
  const [history, setHistory] = useState<HistoryEvent[]>([]);
  const [filter, setFilter] = useState('All');
  const [more, setMore] = useState(true);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async (reset: boolean, f: string) => {
    setLoading(true);
    const tail = history.length && !reset ? `&before=${history[history.length - 1].id}` : '';
    try {
      const k = kindFor(f);
      const res = await authenticatedFetch(`${DAEMON_URL}/app/events?limit=20${k ? `&kind=${k}` : ''}${tail}`, { cache: 'no-store' });
      if (res.ok) {
        const list: HistoryEvent[] = await res.json();
        setHistory((prev) => (reset ? list : [...prev, ...list]));
        setMore(list.length === 20);
      }
    } catch { /* keep */ } finally { setLoading(false); }
  }, [history]);

  useEffect(() => { setHistory([]); }, [filter]);
  useEffect(() => { load(true, filter); /* eslint-disable-line */ }, [filter]);

  return (
    <div>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px', marginBottom: '14px' }}>
        {FILTERS.map((f) => (
          <button key={f} onClick={() => setFilter(f)}
            style={{ border: 'none', borderRadius: '999px', padding: '7px 15px', fontSize: '12.5px', fontWeight: 700,
              background: filter === f ? '#4f6bb3' : '#e3e3e3', color: filter === f ? '#fff' : '#4a4f54', cursor: 'pointer' }}>
            {t(FILTER_KEY[f] as never)}
          </button>
        ))}
      </div>
      {history.length === 0 && !loading && <Text as="p" variant="bodySm" tone="subdued">{t('historyNoMatch')}</Text>}
      <div style={{ display: 'flex', flexDirection: 'column', gap: '7px' }}>
        {history.map((e) => {
          const r = historyRow(e);
          return (
            <FeedRow
              key={e.id}
              kind={r.kind}
              label={r.label}
              detail={r.detail}
              right={<RowTime>{when(e.receivedAt)}</RowTime>}
            />
          );
        })}
      </div>
      {more && history.length > 0 && (
        <div style={{ marginTop: '10px' }}>
          <Button onClick={() => load(false, filter)} loading={loading}>{t('showOlder')}</Button>
        </div>
      )}
    </div>
  );
}
