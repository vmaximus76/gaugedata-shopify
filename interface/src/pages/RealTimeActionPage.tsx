import { useState, useCallback, type ReactNode } from 'react';
import { Layout, BlockStack, Text, Button, TextField, Select, Tooltip, Icon } from '@shopify/polaris';
import { InfoIcon } from '@shopify/polaris-icons';
import { authenticatedFetch } from '../lib/authenticatedFetch';
import { auditLine } from '../lib/audit';
import { useAudit, useLiveDiscount } from '../hooks/useControl';
import { Section } from '../components/Section';
import { C, SECTION_COLOR } from '../theme';
import { t } from '../i18n';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

const PERCENT_PRESETS = [10, 15, 20, 25, 30, 50];
const gridRow = {
  display: 'grid',
  gridTemplateColumns: '1fr 1fr',
  gap: '16px',
  alignItems: 'start',
} as const;

function post(body: unknown) {
  return authenticatedFetch(`${DAEMON_URL}/app/actions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

const when = (ms: number) =>
  ms
    ? new Date(ms).toLocaleString('en-US', {
        month: 'short',
        day: 'numeric',
        hour: 'numeric',
        minute: '2-digit',
        hour12: true,
      })
    : '';

/** A field label with the explanation tucked behind a hover-info icon
 * instead of a permanent line of text under the field -- the UI stays
 * scannable, the explanation is still one hover away, not gone. */
function FieldLabel({ text, info }: { text: string; info?: string }) {
  return (
    <span style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
      {text}
      {info && (
        <Tooltip content={info} dismissOnMouseOut>
          <span style={{ display: 'inline-flex', color: '#8c9196', cursor: 'help' }}>
            <Icon source={InfoIcon} />
          </span>
        </Tooltip>
      )}
    </span>
  );
}

function StepCard({
  n,
  title,
  hint,
  done,
  current,
  children,
}: {
  n: number;
  title: string;
  hint?: string;
  done: boolean;
  current: boolean;
  children: ReactNode;
}) {
  const accent = done || current ? C.green : '#c9ccd1';
  const ring = done || current ? C.green : '#b5b9bf';
  return (
    <div
      style={{
        display: 'flex',
        gap: '14px',
        padding: '16px',
        borderRadius: '12px',
        borderLeft: `4px solid ${accent}`,
        background: current ? '#ffffff' : '#f6f6f8',
        boxShadow: current ? '0 0 0 1px rgba(31,157,85,0.35), 0 4px 14px rgba(31,157,85,0.12)' : 'none',
        transition: 'background 0.15s ease, box-shadow 0.15s ease',
      }}
    >
      <div
        aria-hidden="true"
        style={{
          flex: '0 0 auto',
          width: '30px',
          height: '30px',
          borderRadius: '50%',
          background: done ? C.green : '#ffffff',
          border: `1px solid ${ring}`,
          color: done ? '#fff' : ring,
          boxSizing: 'border-box',
          fontSize: '14px',
          fontWeight: 800,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
        }}
      >
        {done ? '\u2713' : n}
      </div>
      <div style={{ minWidth: 0, flex: 1 }}>
        <div style={{ fontSize: '15px', fontWeight: 700, color: '#202223' }}>{title}</div>
        {hint && (
          <div style={{ fontSize: '13px', fontWeight: 500, color: '#5c5f62', margin: '3px 0 12px', lineHeight: 1.45 }}>
            {hint}
          </div>
        )}
        <div style={{ marginTop: hint ? 0 : '10px' }}>{children}</div>
      </div>
    </div>
  );
}

/** A small mock of the storefront banner, so the merchant sees the result as they fill in the steps. */
function BannerPreview({ headline, percent, code, hours }: { headline: string; percent: string; code: string | null; hours: string }) {
  const left = hours ? `${Number(hours) - 1}h 59m` : '';
  return (
    <div>
      <div style={{ fontSize: '11px', fontWeight: 800, letterSpacing: '0.05em', textTransform: 'uppercase', color: '#8c9196', marginBottom: '8px' }}>
        {t('previewLabel')}
      </div>
      <div
        style={{
          background: C.green,
          color: '#fff',
          borderRadius: '10px',
          padding: '12px 16px',
          textAlign: 'center',
          font: '600 14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif',
        }}
      >
        {headline.trim() || t('previewHeadline')}
        {percent ? ' \u2014 ' : ''}
        {percent && code !== null && (
          <>
            {'Use code '}
            <span
              style={{
                display: 'inline-block',
                background: '#fff',
                color: '#111',
                border: '2px dashed rgba(0,0,0,.45)',
                borderRadius: '6px',
                padding: '1px 8px',
                margin: '0 2px',
                font: '800 14px ui-monospace,Menlo,Consolas,monospace',
                letterSpacing: '.06em',
              }}
            >
              {code || t('previewCode')}
            </span>
            {` for ${percent}% off`}
          </>
        )}
        {percent && code === null && `${percent}% off, applied automatically`}
        {left && <span style={{ marginLeft: '8px', opacity: 0.85, fontWeight: 700 }}>{`\u00b7 ends in ${left}`}</span>}
      </div>
    </div>
  );
}

type PickedResource = { id: string; handle: string; title: string };

/** Opens Shopify's own product or collection picker via App Bridge. Returns
 * the first selection, or null if the merchant picked nothing / cancelled --
 * real store data, not a typed-in guess. Cast to `any` rather than extending
 * the global `Window` type: App Bridge's resource picker isn't part of the
 * narrower `ShopifyGlobal` shape declared for `idToken` in
 * authenticatedFetch.ts, and this is the only place that needs it. */
async function pickResource(type: 'product' | 'collection'): Promise<PickedResource | null> {
  const bridge = typeof window !== 'undefined' ? (window as unknown as Record<string, any>).shopify : null;
  if (!bridge?.resourcePicker) return null;
  const result = await bridge.resourcePicker({ type, action: 'select', multiple: false });
  const selection = Array.isArray(result) ? result : result?.selection;
  const picked = selection?.[0];
  return picked ? { id: picked.id, handle: picked.handle, title: picked.title } : null;
}

/** Real-Time Action: things you do right now, by hand. */
export function RealTimeActionPage() {
  const { entries } = useAudit(20);
  const { discount: liveDiscount, refresh: refreshLiveDiscount } = useLiveDiscount();
  const [endMsg, setEndMsg] = useState('');

  // Every Select starts unset ("") rather than pre-picked -- a merchant
  // should see, at a glance, which choices they've actually made and which
  // are still sitting untouched, not discover after the fact that "48
  // hours" or "Whole store" was silently decided for them.
  const [headline, setHeadline] = useState('');
  const [discountPercent, setDiscountPercent] = useState('');
  const [customPercent, setCustomPercent] = useState(false);
  const [discountChosen, setDiscountChosen] = useState(false);
  const [duration, setDuration] = useState('');
  const [discountType, setDiscountType] = useState<'' | 'automatic' | 'code'>('');
  const [discountCode, setDiscountCode] = useState('');
  const [scope, setScope] = useState<'' | 'all' | 'product' | 'collection'>('');
  const [resource, setResource] = useState<PickedResource | null>(null);
  const [pickerBusy, setPickerBusy] = useState(false);
  const [specialMsg, setSpecialMsg] = useState('');
  const [refreshMsg, setRefreshMsg] = useState('');

  const durationOptions = [
    { label: t('selectOne'), value: '' },
    { label: t('duration24'), value: '24' },
    { label: t('duration48'), value: '48' },
    { label: t('duration72'), value: '72' },
    { label: t('duration168'), value: '168' },
  ];
  const discountTypeOptions = [
    { label: t('selectOne'), value: '' },
    { label: t('discountTypeAutomatic'), value: 'automatic' },
    { label: t('discountTypeCode'), value: 'code' },
  ];
  const scopeOptions = [
    { label: t('selectOne'), value: '' },
    { label: t('scopeAll'), value: 'all' },
    { label: t('scopeProduct'), value: 'product' },
    { label: t('scopeCollection'), value: 'collection' },
  ];

  const needsDiscountType = Boolean(discountPercent) && !discountType;
  const needsResource = (scope === 'product' || scope === 'collection') && !resource;
  const canSubmit =
    Boolean(headline.trim()) && discountChosen && Boolean(duration) && Boolean(scope) && !needsDiscountType && !needsResource;

  // Each step is done once its choices are made; the first unfinished one is
  // highlighted so the order is obvious.
  const stepDone = [
    Boolean(headline.trim()),
    discountChosen && !needsDiscountType,
    Boolean(scope) && !needsResource,
    Boolean(duration),
  ];
  const currentStep = stepDone.indexOf(false); // -1 when everything is filled in

  const chooseResource = useCallback(async () => {
    if (scope !== 'product' && scope !== 'collection') return;
    setPickerBusy(true);
    try {
      const picked = await pickResource(scope);
      if (picked) setResource(picked);
    } finally {
      setPickerBusy(false);
    }
  }, [scope]);

  const sendSpecial = useCallback(async () => {
    if (!canSubmit) return;
    const scoped = scope === 'product' || scope === 'collection';
    setSpecialMsg(t('sending'));
    try {
      const res = await post({
        type: 'sale_push',
        target: scoped && resource ? `${scope}s/${resource.handle}` : 'storefront',
        value: headline + (discountPercent ? ` — ${discountPercent}% off` : ''),
        headline,
        discountPercent,
        hours: duration,
        discountType: discountType || 'automatic',
        discountCode: discountType === 'code' ? discountCode : undefined,
        targetKind: scoped ? scope : undefined,
        targetGid: scoped ? resource?.id : undefined,
        targetHandle: scoped ? resource?.handle : undefined,
      });
      const data = await res.json().catch(() => null);
      setSpecialMsg(res.ok && data?.note ? data.note : t('couldNotSend'));
      if (res.ok) {
        setHeadline('');
        setDiscountPercent('');
        setDiscountCode('');
        setResource(null);
      }
    } catch {
      setSpecialMsg(t('couldNotSend'));
    }
  }, [canSubmit, headline, discountPercent, duration, discountType, discountCode, scope, resource]);

  const endSpecial = useCallback(async () => {
    setEndMsg(t('stoppingSpecial'));
    try {
      const res = await post({ type: 'sale_end', target: 'storefront', value: 'stop' });
      const data = await res.json().catch(() => null);
      setEndMsg(res.ok && data?.note ? data.note : t('specialStopFailed'));
      if (res.ok) {
        refreshLiveDiscount();
        // Back to a blank form, ready for the next sale.
        setHeadline('');
        setDiscountPercent('');
        setCustomPercent(false);
        setDiscountChosen(false);
        setDuration('');
        setDiscountType('');
        setDiscountCode('');
        setScope('');
        setResource(null);
        setSpecialMsg('');
      }
    } catch {
      setEndMsg(t('specialStopFailed'));
    }
  }, [refreshLiveDiscount]);

  const refreshPages = useCallback(async () => {
    setRefreshMsg(t('refreshing'));
    try {
      const res = await post({ type: 'seo_update', target: 'all', value: 'refresh' });
      setRefreshMsg(res.ok ? t('refreshDone') : t('couldNotRun'));
    } catch {
      setRefreshMsg(t('couldNotRun'));
    }
  }, []);

  return (
    <Layout>
      <Layout.Section>
        <div data-tour="rta-special">
        <Section id="rta-discount" color={SECTION_COLOR.people} title={t('sendSpecial')} bodyPadding="16px">
          <BlockStack gap="300">
              <div style={{ fontSize: '11px', fontWeight: 800, letterSpacing: '0.05em', textTransform: 'uppercase', color: '#8c9196' }}>
                {t('sendSpecialIntro')}
              </div>

              {liveDiscount.active && (
                <div
                  style={{
                    background: '#f1f8f4',
                    border: `1px solid ${C.green}`,
                    borderRadius: '10px',
                    padding: '14px 16px',
                    display: 'flex',
                    gap: '14px',
                    alignItems: 'center',
                    flexWrap: 'wrap',
                    justifyContent: 'space-between',
                  }}
                >
                  <div style={{ minWidth: '200px' }}>
                    <Text as="p" variant="bodySm" tone="subdued">
                      {t('liveNowLabel')}
                    </Text>
                    <Text as="p" variant="bodyMd" fontWeight="semibold">
                      {liveDiscount.headline}
                      {liveDiscount.discount ? ` — ${liveDiscount.discount}` : ''}
                    </Text>
                    <Text as="p" variant="bodySm" tone="subdued">
                      {(liveDiscount.targetPath ? liveDiscount.targetPath : t('liveNowStorewide')) +
                        (liveDiscount.expiresAt
                          ? ` · ${t('liveNowEndsPrefix')}${when(liveDiscount.expiresAt)}`
                          : '')}
                    </Text>
                  </div>
                  <Button variant="primary" tone="critical" onClick={endSpecial}>
                    {t('stopSpecial')}
                  </Button>
                </div>
              )}
              {endMsg && (
                <Text as="p" variant="bodySm" tone="subdued">
                  {endMsg}
                </Text>
              )}

              <StepCard n={1} title={t('step1Title')} hint={t('step1Hint')} done={stepDone[0]} current={currentStep === 0}>
                <TextField
                  label={t('offerLabel')}
                  labelHidden
                  value={headline}
                  onChange={setHeadline}
                  autoComplete="off"
                />
              </StepCard>

              <StepCard n={2} title={t('step2Title')} hint={t('step2Hint')} done={stepDone[1]} current={currentStep === 1}>
                <BlockStack gap="300">
                  <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
                    <Button
                      variant={discountChosen && !discountPercent && !customPercent ? 'primary' : 'secondary'}
                      onClick={() => {
                        setDiscountPercent('');
                        setCustomPercent(false);
                        setDiscountChosen(true);
                      }}
                    >
                      {t('discountNone')}
                    </Button>
                    {PERCENT_PRESETS.map((p) => (
                      <Button
                        key={p}
                        variant={!customPercent && discountPercent === String(p) ? 'primary' : 'secondary'}
                        onClick={() => {
                          setDiscountPercent(String(p));
                          setCustomPercent(false);
                          setDiscountChosen(true);
                        }}
                      >
                        {`${p}%`}
                      </Button>
                    ))}
                    <Button
                      variant={customPercent ? 'primary' : 'secondary'}
                      onClick={() => {
                        setCustomPercent(true);
                        setDiscountPercent('');
                        setDiscountChosen(true);
                      }}
                    >
                      {t('discountCustom')}
                    </Button>
                    {customPercent && (
                      <div style={{ width: '90px' }}>
                        <TextField
                          label={t('discountCustom')}
                          labelHidden
                          autoFocus
                          value={discountPercent}
                          onChange={(v) => setDiscountPercent(v.replace(/[^0-9]/g, '').slice(0, 2))}
                          suffix="%"
                          autoComplete="off"
                        />
                      </div>
                    )}
                  </div>
                  {Boolean(discountPercent) && (
                    <div style={gridRow}>
                      <Select
                        label={<FieldLabel text={t('discountTypeLabel')} info={t('discountTypeHelp')} />}
                        options={discountTypeOptions}
                        value={discountType}
                        onChange={(v) => setDiscountType(v as '' | 'automatic' | 'code')}
                      />
                      {discountType === 'code' && (
                        <TextField
                          label={<FieldLabel text={t('discountCodeLabel')} info={t('discountCodeHelp')} />}
                          placeholder={t('discountCodePlaceholder')}
                          value={discountCode}
                          onChange={(v) => setDiscountCode(v.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 20))}
                          autoComplete="off"
                        />
                      )}
                    </div>
                  )}
                </BlockStack>
              </StepCard>

              <StepCard n={3} title={t('step3Title')} hint={t('step3Hint')} done={stepDone[2]} current={currentStep === 2}>
                <Select
                  label={t('scopeLabel')}
                  labelHidden
                  options={scopeOptions}
                  value={scope}
                  onChange={(v) => {
                    setScope(v as '' | 'all' | 'product' | 'collection');
                    setResource(null);
                  }}
                />
                {(scope === 'product' || scope === 'collection') && (
                  <div style={{ display: 'flex', gap: '10px', alignItems: 'center', marginTop: '10px' }}>
                    <Button onClick={chooseResource} loading={pickerBusy}>
                      {resource
                        ? t('changeResource')
                        : scope === 'product'
                          ? t('chooseProduct')
                          : t('chooseCollection')}
                    </Button>
                    {resource && (
                      <Text as="span" variant="bodySm" fontWeight="semibold">
                        {resource.title}
                      </Text>
                    )}
                  </div>
                )}
              </StepCard>

              <StepCard n={4} title={t('step4Title')} hint={t('step4Hint')} done={stepDone[3]} current={currentStep === 3}>
                <Select
                  label={t('durationLabel')}
                  labelHidden
                  options={durationOptions}
                  value={duration}
                  onChange={setDuration}
                />
              </StepCard>

              <BannerPreview
                headline={headline}
                percent={discountPercent}
                code={discountType === 'code' ? discountCode : null}
                hours={duration}
              />

              <div style={{ display: 'flex', gap: '14px', alignItems: 'stretch', flexWrap: 'wrap' }}>
                <Button variant="primary" onClick={sendSpecial} disabled={!canSubmit}>
                  {t('putInFront')}
                </Button>
                <div
                  style={{
                    flex: '1 1 260px',
                    background: '#f6f6f8',
                    border: '1px solid #e1e3e5',
                    borderRadius: '10px',
                    padding: '14px 16px',
                    display: 'flex',
                    alignItems: 'center',
                  }}
                >
                  <Text as="p" variant="bodyMd" tone={specialMsg ? undefined : 'subdued'}>
                    {specialMsg || (canSubmit ? t('discountReady') : t('discountResultEmpty'))}
                  </Text>
                </div>
              </div>
          </BlockStack>
        </Section></div>
      </Layout.Section>

      <Layout.Section>
        <div data-tour="rta-refresh">
        <Section id="rta-refresh-v2" color={SECTION_COLOR.store} title={t('refreshPages')} defaultOpen={false} bodyPadding="16px">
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
        </Section>
        </div>
      </Layout.Section>

      <Layout.Section>
        <div data-tour="rta-log">
        <Section id="rta-log-v2" muted title={t('recentActions')} defaultOpen={false} bodyPadding="16px">
          <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
            {entries.length === 0 && (
              <Text as="p" variant="bodySm" tone="subdued">
                {t('nothingYet')}
              </Text>
            )}
            {entries.map((e) => (
              <div
                key={e.id}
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
                    minWidth: '52px',
                    flex: '0 0 auto',
                  }}
                >
                  {e.actor === 'merchant' ? t('actorYou') : t('actorScout')}
                </span>
                <span
                  style={{
                    fontSize: '12px',
                    fontWeight: 600,
                    color: '#43474d',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                    flex: '1 1 auto',
                    minWidth: 0,
                  }}
                >
                  {auditLine(e)}
                </span>
                <span style={{ marginLeft: 'auto', fontSize: '11.5px', color: '#9ca0a5', fontWeight: 600, flex: '0 0 auto' }}>
                  {when(e.createdAt)}
                </span>
              </div>
            ))}
          </div>
        </Section>
        </div>
      </Layout.Section>
    </Layout>
  );
}
