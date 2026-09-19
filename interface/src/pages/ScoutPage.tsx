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
import { C, SECTION_COLOR } from '../theme';
import { t } from '../i18n';
import { ago } from '../lib/time';
import { auditDetail } from '../lib/audit';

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

/** A one-line record of something Scout did, from the audit log. */
function ScoutDidRow({ text, at }: { text: string; at: number }) {
  return (
    <div
      style={{
        display: 'flex',
        gap: '9px',
        alignItems: 'center',
        background: '#f7f7f9',
        borderRadius: '7px',
        padding: '4px 12px',
      }}
    >
      <span
        style={{
          fontSize: '10px',
          fontWeight: 800,
          letterSpacing: '0.05em',
          textTransform: 'uppercase',
          color: '#8c9196',
          minWidth: '46px',
          flex: '0 0 auto',
        }}
      >
        {t('actorScout')}
      </span>
      <span
        style={{
          fontSize: '12px',
          fontWeight: 600,
          color: '#43474d',
          flex: '1 1 auto',
          minWidth: 0,
        }}
      >
        {text}
      </span>
      <span style={{ fontSize: '11px', color: '#9ca0a5', fontWeight: 600, flex: '0 0 auto' }}>
        {ago(at)}
      </span>
    </div>
  );
}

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
  const { entries } = useAudit(40);

  const isOn = (k: SettingKey): boolean =>
    ({
      autonomous_seo_update: settings.autonomousSeoUpdate,
      autonomous_fill_seo: settings.autonomousFillSeo,
      autonomous_fill_alt: settings.autonomousFillAlt,
      scout_check_links: settings.scoutCheckLinks,
      search_console_onboarded: settings.searchConsoleOnboarded,
    })[k];

  // Only Scout's own audit rows, and only the ones with something to say.
  const scoutDid = entries.filter((e) => e.action.startsWith('scout_') && e.reason).slice(0, 6);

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

              {scoutDid.length > 0 && (
                <div style={{ marginTop: '6px' }}>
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
                    {t('scoutDidTitle')}
                  </div>
                  <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
                    {scoutDid.map((e) => (
                      <ScoutDidRow key={e.id} text={auditDetail(e)} at={e.createdAt} />
                    ))}
                  </div>
                </div>
              )}
            </BlockStack>
          </Section>
        </div>
      </Layout.Section>
    </Layout>
  );
}
