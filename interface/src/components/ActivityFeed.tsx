import { useState } from 'react';
import type { Broadcast } from '../hooks/useLiveMetrics';
import { ago } from '../lib/time';
import { t } from '../i18n';
import { visitorColors } from '../lib/visitors';
import { FeedRow, FeedChip, FeedEmpty, RowTime, KindIcon } from './FeedRow';
import { checkoutProblemSummary } from '../lib/checkoutProblem';
import { CheckoutProblemHelp } from './CheckoutProblemHelp';

/** "/products/the-snow-board" -> "The Snow Board"; "/collections/sale" ->
 *  "Sale collection"; "/" -> "Home page". Falls back to the tidied last
 *  segment for anything else. */
const humanizePath = (raw: string): string => {
  const path = raw.split(/[?#]/)[0].replace(/\/+$/, '');
  const segs = path.split('/').filter(Boolean);
  if (segs.length === 0) return 'Home page';
  const title = (s: string) =>
    decodeURIComponent(s)
      .replace(/[-_]+/g, ' ')
      .trim()
      .replace(/\b\w/g, (c) => c.toUpperCase());
  const last = title(segs[segs.length - 1]);
  switch (segs[0]) {
    case 'products':
      return last;
    case 'collections':
      return segs.length === 1 || segs[1] === 'all' ? 'All collections' : `${last} collection`;
    case 'pages':
    case 'blogs':
      return last;
    default:
      return last || 'Home page';
  }
};

/** The right-hand detail on a feed row — product name, page, search term,
 *  order summary — cleaned up per event kind. Never a raw slug or a stray
 *  leading slash. */
export const prettyDetail = (kind: string, detail: string): string => {
  const d = (detail || '').trim();
  if (!d) return '';
  switch (kind) {
    case 'SEARCH':
      return `“${d.replace(/^["“]+|["”]+$/g, '')}”`;
    // The daemon swaps a bare variant id for the real product name when it
    // can; until then, "Item 12345" reads as an id, not a name.
    case 'CART_ADD':
      return /^\d+$/.test(d) ? `Item ${d}` : d;
    case 'PAGE_VIEW':
    case 'COLLECT':
      return humanizePath(d);
    case 'CHECKOUT_ERROR':
      return checkoutProblemSummary(d);
    case 'ORDER_PLACED': {
      // "$480.00 1 item The Collection Snowboard" -> "$480.00 · The Collection Snowboard"
      const m = d.match(/^\$?([\d.,]+)\s+\d+\s+items?\s+(.+)$/i);
      return m ? `$${m[1]} · ${m[2]}` : d.replace(/^\/+/, '');
    }
    default:
      return d.replace(/^\/+/, '');
  }
};

function Row({ b, session, visitorColor }: { b: Broadcast; session: Broadcast[]; visitorColor?: string }) {
  const [open, setOpen] = useState(false);
  const detail = prettyDetail(b.kind, b.detail);
  const isProblem = b.kind === 'CHECKOUT_ERROR';
  // A problem row always opens: the explanation is the point of it.
  const canExpand = isProblem || (!!b.visitor && session.length > 1);

  return (
    <FeedRow
      kind={b.kind}
      iconColor={visitorColor}
      label={b.message}
      detail={detail}
      onClick={canExpand ? () => setOpen((v) => !v) : undefined}
      right={
        <>
          {b.device && <FeedChip>{b.device}</FeedChip>}
          {b.source && b.source !== 'Direct' && <FeedChip>{b.source}</FeedChip>}
          <RowTime>{ago(b.at)}</RowTime>
        </>
      }
    >
      {open && isProblem && (
        <div style={{ padding: '0 12px 10px 30px' }}>
          <CheckoutProblemHelp detail={b.detail} />
        </div>
      )}
      {open && session.length > 1 && (
        <div style={{ padding: '0 12px 10px 30px' }}>
          <div style={{ fontSize: '11px', fontWeight: 700, color: '#9498a0', margin: '0 0 6px', letterSpacing: '0.04em' }}>
            {t('feedVisitorPath').toUpperCase()}
            {b.browser ? ` · ${b.browser}` : ''}
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '5px' }}>
            {session.map((s) => (
              <div key={s.id} style={{ display: 'flex', gap: '8px', alignItems: 'center', fontSize: '12px' }}>
                <KindIcon kind={s.kind} />
                <span style={{ fontWeight: 600, color: '#43474d' }}>{s.message}</span>
                <span style={{ color: '#8c9196' }}>{prettyDetail(s.kind, s.detail)}</span>
                <span style={{ marginLeft: 'auto', color: '#9ca0a5', fontWeight: 600 }}>{ago(s.at)}</span>
              </div>
            ))}
          </div>
        </div>
      )}
    </FeedRow>
  );
}

/** "Live" means the last quarter hour. Anything older belongs to Full
 *  History, not a feed the merchant reads as "right now". */
const LIVE_WINDOW_MS = 15 * 60_000;

/**
 * The live activity feed: light rows of what visitors are doing in the last
 * ~15 minutes, newest first. A glyph for the kind, the specific
 * page/product/term, device and traffic source; click a row to see that
 * visitor's whole path.
 */
export function ActivityFeed({ items, limit = 8 }: { items: Broadcast[]; limit?: number }) {
  const cutoff = Date.now() - LIVE_WINDOW_MS;
  const live = items.filter((b) => b.at >= cutoff);

  if (live.length === 0) {
    return <FeedEmpty>{t('feedEmpty')}</FeedEmpty>;
  }
  // Colour the kind glyph by visitor only when there's more than one in
  // view -- a lone visitor needs no colour coding.
  const colors = visitorColors(live);
  const showColors = colors.size > 1;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '7px' }}>
      {live.slice(0, limit).map((b) => (
        <Row
          key={b.id}
          b={b}
          visitorColor={showColors && b.visitor ? colors.get(b.visitor) : undefined}
          session={items
            .filter((x) => b.visitor && x.visitor === b.visitor)
            .sort((a, c) => c.at - a.at)}
        />
      ))}
    </div>
  );
}
