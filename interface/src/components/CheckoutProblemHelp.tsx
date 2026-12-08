import { explainCheckoutProblem, parseCheckoutProblem } from '../lib/checkoutProblem';
import { t } from '../i18n';

const label = {
  fontSize: '11px',
  fontWeight: 700,
  color: '#9498a0',
  letterSpacing: '0.04em',
  margin: '0 0 2px',
} as const;
const body = { fontSize: '12.5px', color: '#43474d', lineHeight: 1.45, margin: 0 } as const;

/** What a checkout problem was and what the merchant can do about it. */
export function CheckoutProblemHelp({ detail }: { detail: string }) {
  const { what, fix } = explainCheckoutProblem(detail);
  const { reason, status } = parseCheckoutProblem(detail);

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
      <div>
        <div style={label}>{t('cpWhat').toUpperCase()}</div>
        <p style={body}>{what}</p>
        {reason && (
          <p style={{ ...body, color: '#6d7175', marginTop: '4px' }}>
            {t('cpShopifySaid')}: “{reason}”{status ? ` (${status})` : ''}
          </p>
        )}
      </div>
      <div>
        <div style={label}>{t('cpFix').toUpperCase()}</div>
        <p style={body}>{fix}</p>
      </div>
    </div>
  );
}
