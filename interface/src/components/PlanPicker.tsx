import { useEffect, useState } from 'react';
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

type Plan = (typeof PLANS)[number];

export const PlanPicker = () => {
  const [busyPlan, setBusyPlan] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [yearly, setYearly] = useState(false);
  // Shopify's name for the shop's one active subscription ("Starter",
  // "Growth (yearly)", ...), or null when there is none. Read live from the
  // daemon, which reconciles against Shopify on every call -- so approve,
  // decline, cancel, and reinstall all land here within one page load.
  // While unknown, plans stay selectable: a locked-out page is worse than a
  // briefly stale one, and the daemon re-checks against Shopify on every
  // subscribe anyway.
  const [currentPlanName, setCurrentPlanName] = useState<string | null>(null);

  const applyBilling = (data: unknown) => {
    const billing = data as { status?: string; planName?: string } | null;
    setCurrentPlanName(
      billing && billing.status === 'active' && typeof billing.planName === 'string' && billing.planName
        ? billing.planName
        : null,
    );
  };

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const response = await authenticatedFetch(`${DAEMON_URL}/app/billing`);
        const data = await response.json().catch(() => null);
        if (!cancelled) applyBilling(data);
      } catch {
        // Leave the plans selectable -- see the state note above.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const refreshCurrentPlan = async () => {
    try {
      const response = await authenticatedFetch(`${DAEMON_URL}/app/billing`);
      const data = await response.json().catch(() => null);
      applyBilling(data);
    } catch {
      // keep showing whatever we had; the next page load reconciles again
    }
  };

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

  const cancelSubscription = async () => {
    setBusyPlan('__cancel__');
    setError(null);
    try {
      const response = await authenticatedFetch(`${DAEMON_URL}/app/billing/cancel`, {
        method: 'POST',
      });
      if (!response.ok) throw new Error('cancel failed');
      // Shopify's cancel is immediate -- re-read so the plans unlock at once.
      await refreshCurrentPlan();
    } catch {
      setError('Could not cancel right now -- reload the page and try again.');
    } finally {
      setBusyPlan(null);
    }
  };

  // A card is the current one when Shopify's subscription name matches the
  // plan's monthly name or its yearly name ("Starter" / "Starter (yearly)").
  const isCurrentCard = (plan: Plan) =>
    currentPlanName === plan.name || currentPlanName === `${plan.name} (yearly)`;

  return (
    <BlockStack gap="400">
      {currentPlanName ? (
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
          Your current plan: {currentPlanName}
          <div style={{ marginTop: '6px' }}>
            <Button
              variant="plain"
              tone="critical"
              loading={busyPlan === '__cancel__'}
              onClick={cancelSubscription}
            >
              Cancel subscription
            </Button>
          </div>
        </div>
      ) : (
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
      )}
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
          const current = isCurrentCard(plan);
          return (
            <div
              key={plan.key}
              style={{
                background: '#ffffff',
                border: current ? '1px solid #1f7ad4' : '1px solid #e3e3e3',
                borderRadius: '12px',
                padding: '16px',
              }}
            >
              <BlockStack gap="200">
                <InlineGrid columns={2} gap="200">
                  <Text as="h3" variant="headingSm">
                    {plan.name}
                  </Text>
                  {current ? (
                    <Badge tone="info">Current plan</Badge>
                  ) : (
                    plan.key === 'growth' && <Badge tone="success">{t('planPopular')}</Badge>
                  )}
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
                  disabled={current || (busyPlan !== null && busyPlan !== planKey)}
                  fullWidth
                  onClick={() => subscribe(planKey)}
                >
                  {current ? 'Current plan' : t('planChoose')}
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
