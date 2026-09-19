import { Layout, BlockStack } from '@shopify/polaris';
import { useLiveMetrics } from '../hooks/useLiveMetrics';
import { useWeeklySummary } from '../hooks/useWeeklySummary';
import { useTriggerInsights } from '../hooks/useControl';
import { Section } from '../components/Section';
import { StatTile } from '../components/StatTile';
import { ActivityFeed } from '../components/ActivityFeed';
import { WeeklySummaryCard } from '../components/WeeklySummaryCard';
import { ActivityHistory } from '../components/ActivityHistory';
import { C, SECTION_COLOR } from '../theme';
import { t } from '../i18n';

/** Now: what's happening. */
export function NowPage() {
  useTriggerInsights();
  const metrics = useLiveMetrics();
  const { summary, loaded } = useWeeklySummary();

  return (
    <Layout>
      <Layout.Section>
        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap', marginBottom: '12px' }} data-tour="today">
          <StatTile size="sm" value={metrics.todayVisitors.toLocaleString()} label={t('statVisitors')} color={C.purple} />
          <StatTile size="sm" value={metrics.todayCartAdds.toLocaleString()} label={t('statAddedToCart')} color={C.purple} />
          <StatTile size="sm" value={metrics.todayCheckouts.toLocaleString()} label={t('statCheckouts')} color={C.green} />
          <StatTile
            size="sm"
            value={metrics.todayProblems.toLocaleString()}
            label={t('statProblems')}
            color={metrics.todayProblems > 0 ? C.pink : C.gray}
          />
        </div>

        <div data-tour="live">
          <Section id="live" color={SECTION_COLOR.people} title={t('liveActivity')}>
            <ActivityFeed items={metrics.broadcasts} limit={10} />
          </Section>
        </div>
      </Layout.Section>

      <Layout.Section>
        <Section id="week" color={SECTION_COLOR.store} title={t('thisWeek')} defaultOpen={false}>
          <WeeklySummaryCard summary={summary} loaded={loaded} />
        </Section>
      </Layout.Section>

      <Layout.Section>
        <Section id="history" muted title={t('fullHistory')} defaultOpen={false} bodyPadding="16px">
          <BlockStack gap="0">
            <ActivityHistory />
          </BlockStack>
        </Section>
      </Layout.Section>
    </Layout>
  );
}
