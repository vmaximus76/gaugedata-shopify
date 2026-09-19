import { BlockStack, Text, Button } from '@shopify/polaris';
import { exportWeeklyCsv, printWeeklyReport, copyWeeklySummary } from '../lib/exportReport';
import { t } from '../i18n';
import { StatTile } from './StatTile';
import { detectLocale } from '../i18n';

export interface WeeklySummary {
  since: number;
  /** Distinct visitors (deduped by browser id), matching the Today tiles. */
  visitors: number;
  /** Raw page-view count. */
  views: number;
  cartAdds: number;
  checkoutStarts: number;
  checkoutErrors: number;
  topPages: Array<{ name: string; count: number }>;
  topItems: Array<{ name: string; count: number }>;
  events: Array<{ payload: string; receivedAt: number }>;
}

const nf = (n: number) => n.toLocaleString(detectLocale());

/** One plain sentence a merchant can read to their partner. */
const headline = (s: WeeklySummary): string => {
  if (s.views === 0) return t('noActivityWeek');
  const parts = [
    t('weekVisitors', { n: nf(s.visitors) }),
    s.cartAdds > 0 ? t('weekCartAdds', { n: nf(s.cartAdds) }) : null,
    s.checkoutStarts > 0 ? t('weekCheckouts', { n: nf(s.checkoutStarts) }) : null,
  ].filter(Boolean);
  let text = `${t('weekPrefix')} ${parts.join(', ')}.`;
  if (s.checkoutErrors > 0) {
    text += ` ${t('weekProblems', { n: s.checkoutErrors })}`;
  }
  return text;
};

const statusPill = (summary: WeeklySummary) => (
  <span
    style={{
      display: 'inline-block',
      padding: '6px 18px',
      borderRadius: '999px',
      background: summary.views > 0 ? '#1F9D55' : '#8c9196',
      color: '#FFFFFF',
      fontWeight: 700,
      fontSize: '13px',
      letterSpacing: '0.05em',
      textTransform: 'uppercase',
      alignSelf: 'flex-start',
    }}
  >
    {summary.views > 0 ? t('activeThisWeek') : t('waiting')}
  </span>
);

const tiles = (s: WeeklySummary) => (
  <BlockStack gap="150">
    <div style={{ display: 'flex', gap: '10px', flexWrap: 'wrap' }}>
      <StatTile value={nf(s.visitors)} label={t('statVisitors')} color="#aa68ab" />
      <StatTile value={nf(s.views)} label={t('statPageViews')} color="#aa68ab" />
      <StatTile value={nf(s.cartAdds)} label={t('statAddedToCart')} color="#aa68ab" />
      <StatTile value={nf(s.checkoutStarts)} label={t('statCheckouts')} color="#1F9D55" />
      <StatTile
        value={nf(s.checkoutErrors)}
        label={t('statProblems')}
        color={s.checkoutErrors > 0 ? '#E01C1C' : '#8c9196'}
      />
    </div>
    <Text as="p" variant="bodySm" tone="subdued">
      {t('weekRolling')}
    </Text>
  </BlockStack>
);

export function WeeklySummaryCard({
  summary,
  loaded,
  variant = 'page',
}: {
  summary: WeeklySummary;
  loaded: boolean;
  variant?: 'box' | 'page';
}) {
  if (variant === 'box') {
    return (
      <BlockStack gap="300">
        {statusPill(summary)}
        {tiles(summary)}
      </BlockStack>
    );
  }

  return (
    <BlockStack gap="400">
      {statusPill(summary)}
      <Text as="p" variant="bodyMd">
        {loaded ? headline(summary) : t('loadingWeek')}
      </Text>
      {tiles(summary)}

      {summary.topPages.length > 0 && (
        <details>
          <summary
            style={{
              cursor: 'pointer',
              fontSize: '13px',
              fontWeight: 700,
              color: '#43474d',
              listStyle: 'revert',
            }}
          >
            {t('busiestPages')}
          </summary>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '6px', marginTop: '8px' }}>
            {summary.topPages.map((p) => (
              <div
                key={p.name}
                style={{
                  display: 'flex',
                  gap: '10px',
                  background: '#f7f7f9',
                  borderRadius: '7px',
                  padding: '4px 12px',
                }}
              >
                <span style={{ fontSize: '12px', fontWeight: 600, color: '#43474d' }}>{p.name}</span>
                <span style={{ marginLeft: 'auto', fontSize: '12px', fontWeight: 700, color: '#4f6bb3' }}>
                  {nf(p.count)}
                </span>
              </div>
            ))}
          </div>
        </details>
      )}

      {summary.views > 0 && (
        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
          <Button onClick={() => printWeeklyReport(summary)}>{t('savePdf')}</Button>
          <Button onClick={() => exportWeeklyCsv(summary)}>{t('exportCsv')}</Button>
          <Button onClick={() => copyWeeklySummary(headline(summary))}>{t('copySummary')}</Button>
        </div>
      )}
    </BlockStack>
  );
}
