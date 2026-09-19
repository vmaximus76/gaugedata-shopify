import { useState } from 'react';
import { BlockStack, Text, Button, InlineGrid, Badge, ButtonGroup } from '@shopify/polaris';
import { authenticatedFetch } from '../lib/authenticatedFetch';
import { t } from '../i18n';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

// Mirrors PLANS in daemon/src/billing.rs -- these are the live prices, and
// the two sides must not drift: the daemon's figures are what Shopify
// actually charges, and a listing or a picker that disagrees with them is a
// common rejection. The per-plan copy lives in the i18n catalogue
// (planStarter*/planGrowth*/planPro*).
//
// `yearly` is the same plan billed once a year at ten months' price. The
// daemon keys those `<key>_annual`, which is what gets posted to /subscribe.
const PLANS = [
  { key: 'starter', name: 'Starter', price: '$19', yearlyPrice: '$190' },
  { key: 'growth', name: 'Growth', price: '$39', yearlyPrice: '$390' },
  { key: 'pro', name: 'Pro', price: '$79', yearlyPrice: '$790' },
] as const;

export const PlanPicker = () => {
  const [busyPlan, setBusyPlan] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [yearly, setYearly] = useState(false);

  const subscribe = async (plan: string) => {
    setBusyPlan(plan);
    setError(null);
    try {
      // Session tokens ride on fetch(), not navigations: ask the daemon for
      // Shopify's confirmation URL, then send the browser there ourselves.
      const response = await authenticatedFetch(
        `${DAEMON_URL}/app/billing/subscribe?plan=${plan}`,
        { method: 'POST' }
      );
      const data = await response.json().catch(() => null);
      if (!response.ok || !data?.confirmationUrl) {
        throw new Error(data?.error ?? `Subscribe failed (${response.status})`);
      }
      // `_top`, not this frame. The confirmation page is on admin.shopify.com,
      // which refuses to be framed -- pointing the iframe at it just renders
      // "admin.shopify.com refused to connect" and no one can ever subscribe.
      // App Bridge turns open(..., '_top') into a top-level navigation.
      open(data.confirmationUrl as string, '_top');
    } catch {
      setError(t('planCouldNotStart'));
      setBusyPlan(null);
    }
  };

  return (
    <BlockStack gap="400">
      <div
        style={{
          background: '#f1f8f4',
          border: '1px solid #1f9d55',
          borderRadius: '10px',
          padding: '11px 14px',
          fontSize: '13.5px',
          fontWeight: 600,
          color: '#12633a',
        }}
      >
        {t('planTrial')}
      </div>
      <Text as="p" variant="bodyMd">
        {t('planIntro')}
      </Text>
      <ButtonGroup variant="segmented">
        <Button pressed={!yearly} onClick={() => setYearly(false)}>
          {t('planMonthly')}
        </Button>
        <Button pressed={yearly} onClick={() => setYearly(true)}>
          {t('planYearly')}
        </Button>
      </ButtonGroup>
      <InlineGrid columns={{ xs: 1, sm: 3 }} gap="300">
        {PLANS.map((plan) => {
          const cap = plan.key === 'starter' ? 'planStarterCap' : plan.key === 'growth' ? 'planGrowthCap' : 'planProCap';
          const over = plan.key === 'starter' ? 'planStarterOver' : plan.key === 'growth' ? 'planGrowthOver' : 'planProOver';
          const included =
            plan.key === 'starter' ? 'planStarterIncluded' : plan.key === 'growth' ? 'planGrowthIncluded' : 'planProIncluded';
          // The daemon's yearly plans are keyed `<key>_annual`.
          const planKey = yearly ? `${plan.key}_annual` : plan.key;
          return (
            <div
              key={plan.key}
              style={{
                background: '#ffffff',
                border: '1px solid #e3e3e3',
                borderRadius: '12px',
                padding: '16px',
              }}
            >
              <BlockStack gap="200">
                <InlineGrid columns={2} gap="200">
                  <Text as="h3" variant="headingSm">
                    {plan.name}
                  </Text>
                  {plan.key === 'growth' && <Badge tone="success">{t('planPopular')}</Badge>}
                </InlineGrid>
                <Text as="p" variant="headingLg" numeric>
                  {yearly ? plan.yearlyPrice : plan.price}
                  <Text as="span" variant="bodySm" tone="subdued">
                    {' '}
                    {yearly ? t('planPerYear') : t('planPer')}
                  </Text>
                </Text>
                {yearly && (
                  <Text as="p" variant="bodySm" tone="success">
                    {t('planYearlySaving')}
                  </Text>
                )}
                <Text as="p" variant="bodySm">
                  {t(included)}
                </Text>
                <Text as="p" variant="bodySm" tone="subdued">
                  {t(over)} · {t(cap)}
                </Text>
                <Button
                  variant={plan.key === 'growth' ? 'primary' : 'secondary'}
                  loading={busyPlan === planKey}
                  disabled={busyPlan !== null && busyPlan !== planKey}
                  fullWidth
                  onClick={() => subscribe(planKey)}
                >
                  {t('planChoose')}
                </Button>
              </BlockStack>
            </div>
          );
        })}
      </InlineGrid>
      <Text as="p" variant="bodySm" tone="subdued">
        {t('planMetered')}
      </Text>
      {error && (
        <Text as="p" variant="bodySm" tone="critical">
          {error}
        </Text>
      )}
    </BlockStack>
  );
};
