import { C } from '../theme';
import { t } from '../i18n';

/**
 * The live store-activity strip: one bar per 2-minute slot over the last
 * hour, tallest = busiest. Sits under the header on every page so the store
 * always reads as alive. Labelled so it explains itself.
 */
export function ActivityStrip({ buckets, live }: { buckets: number[]; live: boolean }) {
  const max = Math.max(1, ...buckets);
  const total = buckets.reduce((a, b) => a + b, 0);

  return (
    <div
      style={{
        background: '#ffffff',
        borderRadius: '12px',
        boxShadow: '0 1px 0 rgba(0,0,0,0.05), 0 0 1px rgba(0,0,0,0.12)',
        padding: '12px 16px',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', marginBottom: '8px' }}>
        <span
          style={{
            fontSize: '11px',
            fontWeight: 800,
            letterSpacing: '0.04em',
            textTransform: 'uppercase',
            color: '#5c5f62',
          }}
        >
          {t('stripTitle')}
        </span>
        <span style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: '6px' }}>
          <span
            className={live ? 'gd-pulse-dot-inline' : undefined}
            style={{
              width: '8px',
              height: '8px',
              borderRadius: '50%',
              background: live ? C.purple : '#8c9196',
            }}
          />
          <span
            style={{
              fontSize: '11px',
              fontWeight: 800,
              letterSpacing: '0.04em',
              textTransform: 'uppercase',
              color: live ? C.purple : '#8c9196',
            }}
          >
            {live ? t('stripLive') : t('stripWaiting')}
          </span>
        </span>
      </div>

      <div style={{ display: 'flex', alignItems: 'flex-end', gap: '3px', height: '40px' }}>
        {buckets.map((n, i) => {
          const h = 4 + (n / max) * 34;
          return (
            <div
              key={i}
              title={String(n)}
              style={{
                flex: 1,
                height: `${h}px`,
                borderRadius: '3px',
                background: n === 0 ? '#e6e8ef' : C.purple,
                transition: 'height 0.4s ease',
              }}
            />
          );
        })}
      </div>

      <div style={{ display: 'flex', marginTop: '5px' }}>
        <span style={{ fontSize: '10.5px', fontWeight: 600, color: '#8c9196' }}>{t('stripAnHourAgo')}</span>
        <span style={{ marginLeft: 'auto', fontSize: '10.5px', fontWeight: 700, color: C.purple }}>
          {t('stripNow')}
        </span>
      </div>

      <div style={{ fontSize: '11.5px', fontWeight: 500, color: '#6d7175', marginTop: '6px' }}>
        {total > 0 ? t('stripCaptionCount', { n: total }) : t('stripCaptionEmpty')}
      </div>
    </div>
  );
}
