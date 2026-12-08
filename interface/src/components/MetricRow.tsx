import { useState } from 'react';
import { Grid } from '@shopify/polaris';
import { CheckoutProblemHelp } from './CheckoutProblemHelp';
import { checkoutProblemSummary } from '../lib/checkoutProblem';
import { ago } from '../lib/time';
import type { DashboardMetrics } from '../hooks/useLiveMetrics';
import { CircularGauge } from './CircularGauge';
import { SectionBar } from './SectionBar';
import { Sparkline } from './Sparkline';
import { ActivityStrip } from './ActivityStrip';
import { CARD_COLOR } from '../theme';
import { t } from '../i18n';

function HeaderCard({
  title,
  color,
  gauge,
  big,
  sub,
  subTone,
  sparkData,
  sparkInvert,
  onSubClick,
  subOpen,
}: {
  title: string;
  color: string;
  gauge: { value: number; max: number; label: string };
  big: string;
  sub: string;
  subTone?: string;
  sparkData: number[];
  sparkInvert?: boolean;
  /** Makes the sub line a toggle (used to open today's problem list). */
  onSubClick?: () => void;
  subOpen?: boolean;
}) {
  return (
    <div
      style={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        background: '#ffffff',
        borderRadius: '12px',
        boxShadow: '0 1px 0 rgba(0,0,0,0.05), 0 0 1px rgba(0,0,0,0.12)',
        overflow: 'hidden',
      }}
    >
      <SectionBar color={color}>{title}</SectionBar>
      <div style={{ padding: '14px 16px', display: 'flex', flexDirection: 'column', gap: '10px', flex: 1 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: '14px' }}>
          <div style={{ flex: '0 0 auto' }}>
            <CircularGauge value={gauge.value} maxValue={gauge.max} label={gauge.label} color={color} size={92} strokeWidth={10} />
          </div>
          <div style={{ minWidth: 0 }}>
            <div style={{ fontSize: '30px', fontWeight: 800, color, lineHeight: 1.1 }}>{big}</div>
            {onSubClick ? (
              <button
                type="button"
                onClick={onSubClick}
                aria-expanded={subOpen}
                style={{
                  all: 'unset',
                  cursor: 'pointer',
                  fontSize: '12.5px',
                  fontWeight: 700,
                  color: subTone ?? '#8c9196',
                  marginTop: '4px',
                  textDecoration: 'underline',
                  textUnderlineOffset: '2px',
                }}
              >
                {sub} {subOpen ? '▴' : '▾'}
              </button>
            ) : (
              <div style={{ fontSize: '12.5px', fontWeight: 700, color: subTone ?? '#8c9196', marginTop: '4px' }}>
                {sub}
              </div>
            )}
          </div>
        </div>
        {/* Fixed-height slot so every card is the same size, sparkline or not. */}
        <div style={{ marginTop: 'auto', height: '34px', display: 'flex', alignItems: 'flex-end' }}>
          <Sparkline data={sparkData} color={color} invert={sparkInvert} width={160} height={34} />
        </div>
      </div>
    </div>
  );
}

/**
 * The header, mounted above every page. Three equal-size data cards + a live
 * activity strip so the store always reads as alive.
 */
export function MetricRow({ metrics }: { metrics: DashboardMetrics }) {
  const success = 100 - metrics.checkoutErrorRate;
  const cell = { xs: 6, sm: 6, md: 2, lg: 4, xl: 4 } as const;
  const [problemsOpen, setProblemsOpen] = useState(false);
  const hasProblems = metrics.todayProblems > 0;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '12px' }}>
      <Grid>
        <Grid.Cell columnSpan={cell}>
          <HeaderCard
            title={t('cardSpeed')}
            color={CARD_COLOR.speed}
            gauge={{ value: metrics.storeSpeedMs, max: 4000, label: t('gaugeMsNow') }}
            big={`${metrics.storeSpeedMs}ms`}
            sub={metrics.todaySpeedAvgMs ? t('speedAvgToday', { n: metrics.todaySpeedAvgMs }) : t('speedMeasuring')}
            sparkData={metrics.speedHistory}
            sparkInvert
          />
        </Grid.Cell>
        <Grid.Cell columnSpan={cell}>
          <HeaderCard
            title={t('cardShoppers')}
            color={CARD_COLOR.shoppers}
            gauge={{ value: metrics.liveShoppers, max: 50, label: t('gaugeOnline') }}
            big={String(metrics.liveShoppers)}
            sub={t('visitorsToday', { n: metrics.todayVisitors })}
            sparkData={metrics.activityStrip}
          />
        </Grid.Cell>
        <Grid.Cell columnSpan={cell}>
          <HeaderCard
            title={t('cardCheckout')}
            color={CARD_COLOR.checkout}
            gauge={{ value: success, max: 100, label: t('gaugePctOk') }}
            big={`${success}%`}
            sub={
              metrics.todayProblems > 0
                ? t(metrics.todayProblems === 1 ? 'problemToday' : 'problemsToday', { n: metrics.todayProblems })
                : t(metrics.todayCheckouts === 1 ? 'checkoutToday' : 'checkoutsToday', { n: metrics.todayCheckouts })
            }
            subTone={hasProblems ? '#E01C1C' : undefined}
            sparkData={metrics.successHistory}
            onSubClick={hasProblems ? () => setProblemsOpen((v) => !v) : undefined}
            subOpen={problemsOpen}
          />
        </Grid.Cell>
      </Grid>

      {hasProblems && problemsOpen && (
        <div
          style={{
            background: '#ffffff',
            borderRadius: '12px',
            boxShadow: '0 1px 0 rgba(0,0,0,0.05), 0 0 1px rgba(0,0,0,0.12)',
            padding: '14px 16px',
            display: 'flex',
            flexDirection: 'column',
            gap: '14px',
          }}
        >
          <div style={{ fontSize: '13px', fontWeight: 800, color: '#303030' }}>{t('cpTodayTitle')}</div>
          {metrics.todayProblemList.map((p) => (
            <div key={p.id} style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
              <div style={{ display: 'flex', gap: '8px', fontSize: '12.5px', fontWeight: 700, color: '#43474d' }}>
                <span>{checkoutProblemSummary(p.detail) || t('actCheckoutProblem')}</span>
                <span style={{ marginLeft: 'auto', color: '#9ca0a5', fontWeight: 600 }}>{ago(p.at)}</span>
              </div>
              <CheckoutProblemHelp detail={p.detail} />
            </div>
          ))}
        </div>
      )}

      <ActivityStrip buckets={metrics.activityStrip} live={metrics.mode === 'live'} />
    </div>
  );
}
