import { t } from '../i18n';

/**
 * A CHECKOUT_ERROR event, unpacked. The storefront tracker sends
 *   <step>~<http status>~<page path>~<Shopify's reason>
 * after "CHECKOUT_ERROR:". Events recorded before the tracker captured
 * this carry no detail at all; every field is then empty.
 */
export interface CheckoutProblem {
  step: 'cart' | 'checkout' | '';
  status: number;
  path: string;
  /** Shopify's own wording, e.g. "The product 'Ski Wax' is already sold out." */
  reason: string;
}

export const parseCheckoutProblem = (detail: string): CheckoutProblem => {
  const [step = '', status = '', path = '', ...rest] = (detail || '').split('~');
  return {
    step: step === 'cart' || step === 'checkout' ? step : '',
    status: Number(status) || 0,
    path,
    reason: rest.join('~').trim(),
  };
};

/** "/products/selling-plans-ski-wax" -> "Selling Plans Ski Wax". */
const productName = (path: string): string => {
  const m = path.match(/\/products\/([^/?#]+)/);
  if (!m) return '';
  return decodeURIComponent(m[1])
    .replace(/[-_]+/g, ' ')
    .trim()
    .replace(/\b\w/g, (c) => c.toUpperCase());
};

/** Short line for a feed row: where it happened and Shopify's reason. */
export const checkoutProblemSummary = (detail: string): string => {
  const p = parseCheckoutProblem(detail);
  if (!p.step) return '';
  const where = productName(p.path) || (p.step === 'cart' ? t('cpAddToCart') : t('cpCheckout'));
  return p.reason ? `${where} · ${p.reason}` : where;
};

/** Plain-language "what happened" and "how to fix it" for one problem. */
export const explainCheckoutProblem = (detail: string): { what: string; fix: string } => {
  const p = parseCheckoutProblem(detail);
  const product = productName(p.path);
  const r = p.reason.toLowerCase();

  if (!p.step) return { what: t('cpWhatUnknown'), fix: t('cpFixUnknown') };

  const what =
    p.step === 'cart'
      ? product
        ? t('cpWhatCartProduct', { product })
        : t('cpWhatCart')
      : t('cpWhatCheckout');

  let fix: string;
  if (p.status === 0) fix = t('cpFixNetwork');
  else if (/selling.?plan|subscription/.test(r)) fix = t('cpFixSellingPlan');
  // Before the stock check: "unavailable" would otherwise match "available".
  else if (p.status === 404 || /not found|unavailable|cannot find/.test(r)) fix = t('cpFixMissing');
  else if (/sold out|out of stock|inventory|only (add )?\d+|quantity|available/.test(r)) fix = t('cpFixStock');
  else if (p.status === 429) fix = t('cpFixRateLimit');
  else if (p.status >= 500) fix = t('cpFixShopifyDown');
  else fix = t('cpFixGeneric');

  return { what, fix };
};
