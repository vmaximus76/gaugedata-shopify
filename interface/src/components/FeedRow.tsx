import type { ComponentType, ReactNode, SVGProps } from 'react';
import {
  PageIcon,
  SearchIcon,
  CartIcon,
  CollectionIcon,
  CreditCardIcon,
  AlertTriangleIcon,
  OrderIcon,
  DiscountIcon,
} from '@shopify/polaris-icons';

type IconCmp = ComponentType<SVGProps<SVGSVGElement>>;

/** One small glyph per event kind — the shape says what happened, so the
 *  row text stays short and light. Shared by every feed (Live Activity,
 *  Recent Orders, Full History) so a row looks the same everywhere. */
export const KIND_ICON: Record<string, IconCmp> = {
  PAGE_VIEW: PageIcon,
  SEARCH: SearchIcon,
  COLLECT: CollectionIcon,
  CART_ADD: CartIcon,
  CHECKOUT_START: CreditCardIcon,
  CHECKOUT_ERROR: AlertTriangleIcon,
  ORDER_PLACED: OrderIcon,
  DISCOUNT_CREATED: DiscountIcon,
  DISCOUNT_ENDED: DiscountIcon,
};

/** Parse a raw wire payload (`[visitorId|]KIND:detail[|source]`) into its
 *  kind and detail — for feeds that only have the packed string and no
 *  broken-out fields from the API (older daemon). */
export const parsePayload = (raw: string): { kind: string; detail: string } => {
  let segs = raw.split('|');
  if (segs.length > 1 && !segs[0].includes(':')) segs = segs.slice(1);
  if (segs.length > 1 && !segs[segs.length - 1].includes(':')) segs = segs.slice(0, -1);
  const [kind, detail] = segs.join('|').split(/:(.*)/s);
  return { kind: kind || 'PAGE_VIEW', detail: detail || '' };
};

export const FeedChip = ({ children }: { children: ReactNode }) => (
  <span
    style={{
      fontSize: '11px',
      fontWeight: 600,
      color: '#6d7175',
      background: '#eceef1',
      borderRadius: '5px',
      padding: '1px 6px',
      whiteSpace: 'nowrap',
    }}
  >
    {children}
  </span>
);

export const KindIcon = ({ kind, color = '#9498a0' }: { kind: string; color?: string }) => {
  const Cmp = KIND_ICON[kind] ?? PageIcon;
  return (
    <span style={{ width: '15px', height: '15px', flex: '0 0 auto', display: 'inline-flex' }}>
      <Cmp width={15} height={15} fill={color} />
    </span>
  );
};

/** One feed row: kind glyph, short label, muted detail, and whatever goes
 *  on the right (chips + time, or just a time). Same padding, type, and
 *  radius on every screen. `onClick` makes it a toggle; `children` is the
 *  expanded body under it. */
export function FeedRow({
  kind,
  iconColor,
  label,
  detail,
  right,
  onClick,
  children,
}: {
  kind: string;
  iconColor?: string;
  label: string;
  detail?: string;
  right?: ReactNode;
  onClick?: () => void;
  children?: ReactNode;
}) {
  return (
    <div style={{ borderRadius: '7px', background: '#f7f7f9' }}>
      <button
        onClick={onClick}
        style={{
          all: 'unset',
          display: 'flex',
          alignItems: 'center',
          gap: '9px',
          padding: '4px 12px',
          width: '100%',
          boxSizing: 'border-box',
          cursor: onClick ? 'pointer' : 'default',
        }}
      >
        <KindIcon kind={kind} color={iconColor} />
        <span style={{ fontSize: '12px', fontWeight: 600, color: '#43474d', flex: '0 0 auto' }}>{label}</span>
        {detail && (
          <span
            style={{
              fontSize: '12px',
              fontWeight: 500,
              color: '#8c9196',
              overflow: 'hidden',
              textOverflow: 'ellipsis',
              whiteSpace: 'nowrap',
              flex: '1 1 auto',
              minWidth: 0,
            }}
          >
            {detail}
          </span>
        )}
        {right && (
          <span style={{ marginLeft: 'auto', display: 'flex', gap: '5px', alignItems: 'center', flex: '0 0 auto' }}>
            {right}
          </span>
        )}
      </button>
      {children}
    </div>
  );
}

export const RowTime = ({ children }: { children: ReactNode }) => (
  <span style={{ fontSize: '11.5px', fontWeight: 600, color: '#9ca0a5', minWidth: '50px', textAlign: 'right' }}>
    {children}
  </span>
);

/** The empty-state box every feed shows when it has no rows yet. */
export const FeedEmpty = ({ children }: { children: ReactNode }) => (
  <div
    style={{
      background: '#f7f7f9',
      borderRadius: '8px',
      padding: '20px 16px',
      textAlign: 'center',
      color: '#8c9196',
      fontSize: '13px',
      fontWeight: 500,
    }}
  >
    {children}
  </div>
);
