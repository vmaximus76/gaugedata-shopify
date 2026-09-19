import type { AuditEntry } from '../hooks/useControl';

const sentence = (s: string) => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);

// The daemon's action slugs -> a readable label. Anything not listed falls
// back to the slug with underscores swapped for spaces and the first letter
// capitalised.
const ACTION_LABEL: Record<string, string> = {
  product_refresh_started: 'Refreshing product pages',
  product_refresh_done: 'Refreshed product pages',
  special_offer_live: 'Discount started',
  special_offer_ended: 'Discount stopped',
  special_offer_discount_failed: 'Discount didn’t stop cleanly',
  price_adjusted: 'Price changed',
  price_adjust_not_found: 'Price change failed',
  price_adjust_failed: 'Price change failed',
  setting_changed: 'Setting changed',
  alert_approved: 'Approved a finding',
  alert_dismissed: 'Skipped a finding',
  scout_fill_seo: 'Filled product descriptions',
  scout_fill_alt: 'Added image alt text',
  scout_coll_seo: 'Filled collection descriptions',
  scout_refresh_stale: 'Refreshed product pages',
};

/** One readable line for an audit-log entry: "Label — detail". */
export function auditLine(e: AuditEntry): string {
  const label = ACTION_LABEL[e.action] ?? sentence(e.action.replaceAll('_', ' '));
  // `setting_changed` carries a raw "key = value" reason — not worth showing.
  if (e.action === 'setting_changed' || !e.reason) return label;
  return `${label} — ${sentence(e.reason)}`;
}

/** Just the detail sentence, capitalised — for the Scout activity feed. */
export function auditDetail(e: AuditEntry): string {
  if (e.reason) return sentence(e.reason);
  return ACTION_LABEL[e.action] ?? sentence(e.action.replaceAll('_', ' '));
}
