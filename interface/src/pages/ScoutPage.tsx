import { useState, useCallback } from 'react';
import { Layout, Card, BlockStack, Text, Button } from '@shopify/polaris';
import { useNavigate } from 'react-router-dom';
import { useWeeklySummary } from '../hooks/useWeeklySummary';
import {
  useSettings,
  useAlerts,
  useAudit,
  useTriggerInsights,
  type SettingKey,
  type Alert,
} from '../hooks/useControl';
import { Section } from '../components/Section';
import { ToggleRow } from '../components/ToggleRow';
import { ActionLog } from '../components/ActionLog';
import { postAction } from '../lib/actions';
import { C, SECTION_COLOR } from '../theme';
import { t } from '../i18n';

// Two levels only: this needs you now (pink), or it can wait (muted).
const SEVERITY_DOT: Record<string, string> = {
  critical: C.pink,
  high: C.pink,
  medium: '#8c9196',
  low: '#8c9196',
};

// Findings that involve a price or a discount never execute on a tap --
// Scout doesn't touch money. The button takes the merchant to the
// Real-Time Action page to set the numbers and run it themselves.
const ROUTES_TO_SETUP = new Set(['price_adjust', 'sale_push']);

function Finding({
  alert,
  busy,
  onDo,
  onSetup,
  onSkip,
}: {
  alert: Alert;
  busy: boolean;
  onDo: () => void;
  onSetup: () => void;
  onSkip: () => void;
}) {
  let type = '';
  try {
    type = JSON.parse(alert.recommendedActionJson).type ?? '';
  } catch {
    /* ignore */
  }
  // "info" findings are things to look at, not a fix Scout can carry out --
  // one button, "Got it".
  const infoOnly = type === 'info' || type === '' || type === 'none';
  const routesToSetup = ROUTES_TO_SETUP.has(type);

  return (
    <Card background="bg-surface-secondary">
      <BlockStack gap="300">
        <div style={{ display: 'flex', alignItems: 'center', gap: '9px' }}>
          <span
            style={{
              width: '10px',
              height: '10px',
              borderRadius: '50%',
              background: SEVERITY_DOT[alert.severity] ?? '#8c9196',
              flex: '0 0 auto',
            }}
          />
          <Text variant="headingSm" as="h3">
            {alert.title}
          </Text>
        </div>
        <Text as="p" variant="bodyMd">
          {alert.detail}
        </Text>
        <div style={{ display: 'flex', gap: '8px' }}>
          {infoOnly ? (
            <Button onClick={onSkip} loading={busy}>
              {t('findingGotIt')}
            </Button>
          ) : (
            <>
              <Button
                variant="primary"
                onClick={routesToSetup ? onSetup : onDo}
                loading={busy}
              >
                {routesToSetup ? t('findingSetup') : type === 'seo_update' ? t('doSeo') : t('findingDo')}
              </Button>
              <Button onClick={onSkip} disabled={busy}>
                {t('findingSkip')}
              </Button>
            </>
          )}
        </div>
      </BlockStack>
    </Card>
  );
}

/**
 * The upkeep Scout does on its own. Off by default; each is independent.
 * None of these touch prices or discounts.
 */
const ACTIONS: Array<{ key: SettingKey; title: string; blurb: string }> = [
  { key: 'autonomous_fill_seo', title: 'actFillSeoTitle', blurb: 'actFillSeoBlurb' },
  { key: 'autonomous_fill_alt', title: 'actFillAltTitle', blurb: 'actFillAltBlurb' },
  { key: 'autonomous_seo_update', title: 'actCollSeoTitle', blurb: 'actCollSeoBlurb' },
  { key: 'scout_check_links', title: 'actLinksTitle', blurb: 'actLinksBlurb' },
];

/**
 * Scout: what needs a look (Live Scout Review) and the upkeep it handles on
 * its own (Live Scout Actions).
 */
export function ScoutPage() {
  useTriggerInsights();
  const navigate = useNavigate();
  const { summary, loaded } = useWeeklySummary();
  const { alerts, loaded: alertsLoaded, busy, decide } = useAlerts('pending');
  const { settings, loaded: settingsLoaded, saving, toggle } = useSettings();
  const { entries } = useAudit(20);
  const [refreshMsg, setRefreshMsg] = useState('');

  const refreshPages = useCallback(async () => {
    setRefreshMsg(t('refreshing'));
    try {
      const res = await postAction({ type: 'seo_update', target: 'all', value: 'refresh' });
      setRefreshMsg(res.ok ? t('refreshDone') : t('couldNotRun'));
    } catch {
      setRefreshMsg(t('couldNotRun'));
    }
  }, []);

  const isOn = (k: SettingKey): boolean =>
    ({
      autonomous_seo_update: settings.autonomousSeoUpdate,
      autonomous_fill_seo: settings.autonomousFillSeo,
      autonomous_fill_alt: settings.autonomousFillAlt,
      scout_check_links: settings.scoutCheckLinks,
      search_console_onboarded: settings.searchConsoleOnboarded,
    })[k];

  return (
    <Layout>
      <Layout.Section>
        <div data-tour="scout-review">
          <Section
            id="scout-found"
            color={SECTION_COLOR.people}
            title={t('scoutFound')}
            bodyPadding="16px"
          >
            <BlockStack gap="400">
              {!alertsLoaded && (
                <Text as="p" variant="bodyMd" tone="subdued">
                  {t('loading')}
                </Text>
              )}
              {alertsLoaded && alerts.length === 0 && (
                <Text as="p" variant="bodyMd">
                  {loaded && summary.views > 0 ? t('scoutWatching') : t('scoutWillSurface')}
                </Text>
              )}
              {alerts.map((a) => (
                <Finding
                  key={a.id}
                  alert={a}
                  busy={busy === a.id}
                  onDo={() => decide(a.id, 'approve')}
                  onSetup={() => {
                    decide(a.id, 'dismiss');
                    navigate('/action');
                  }}
                  onSkip={() => decide(a.id, 'dismiss')}
                />
              ))}
            </BlockStack>
          </Section>
        </div>
      </Layout.Section>

      <Layout.Section>
        <div data-tour="scout-actions">
          <Section
            id="scout-auto"
            color={SECTION_COLOR.money}
            title={t('scoutCanHandle')}
            bodyPadding="16px"
          >
            <BlockStack gap="300">
              {ACTIONS.map((row) => (
                <ToggleRow
                  key={row.key}
                  title={t(row.title as never)}
                  description={t(row.blurb as never)}
                  on={isOn(row.key)}
                  accent={C.green}
                  disabled={!settingsLoaded}
                  loading={saving === row.key}
                  onToggle={() => toggle(row.key, !isOn(row.key))}
                />
              ))}

              <div data-tour="scout-refresh" style={{ marginTop: '6px' }}>
                <div
                  style={{
                    fontSize: '11px',
                    fontWeight: 800,
                    letterSpacing: '0.05em',
                    textTransform: 'uppercase',
                    color: '#8c9196',
                    marginBottom: '8px',
                  }}
                >
                  {t('refreshStorePages')}
                </div>
                <BlockStack gap="300">
                  <Text as="p" variant="bodyMd">
                    {t('refreshIntro')}
                  </Text>
                  <div style={{ display: 'flex', gap: '10px', alignItems: 'center' }}>
                    <Button variant="primary" onClick={refreshPages}>
                      {t('refreshNow')}
                    </Button>
                    {refreshMsg && (
                      <Text as="span" variant="bodySm" tone="subdued">
                        {refreshMsg}
                      </Text>
                    )}
                  </div>
                </BlockStack>
              </div>
            </BlockStack>
          </Section>
        </div>
      </Layout.Section>

      <Layout.Section>
        <div data-tour="scout-log">
          <Section id="scout-log" muted title={t('recentActions')} defaultOpen={false} bodyPadding="16px">
            <ActionLog entries={entries} />
          </Section>
        </div>
      </Layout.Section>
    </Layout>
  );
}
