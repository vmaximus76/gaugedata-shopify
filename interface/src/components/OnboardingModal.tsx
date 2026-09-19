import type { ReactNode } from 'react';
import { Modal, Text, BlockStack, Button, InlineStack } from '@shopify/polaris';
import { t } from '../i18n';

// Theme-editor deep link that drops the merchant straight onto the App
// embeds panel with the GaugeData toggle highlighted. Per Shopify's docs
// the first segment of activateAppId is the app's api_key — i.e. the
// client_id from shopify.app.toml — NOT the theme extension's uid. Getting
// this wrong is why the panel opened without our block selected.
// https://shopify.dev/docs/apps/build/online-store/theme-app-extensions/configuration#app-embed-block-deep-linking
const APP_CLIENT_ID = 'd23a1b3dd2b4376e14272dd148ee6485';
const TRACKER_BLOCK = 'tracker';

const ACCENT = '#4f6bb3';

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <div
      style={{
        background: '#f4f5f8',
        border: '1px solid #e3e5ea',
        borderRadius: '12px',
        padding: '18px 18px 20px',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: '10px', marginBottom: '10px' }}>
        <span
          style={{
            flex: '0 0 auto',
            width: '26px',
            height: '26px',
            borderRadius: '50%',
            background: ACCENT,
            color: '#fff',
            fontWeight: 800,
            fontSize: '14px',
            display: 'inline-flex',
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          {n}
        </span>
        <span
          style={{
            fontFamily: "'Montserrat', -apple-system, sans-serif",
            fontWeight: 800,
            fontSize: '16px',
            color: '#1f2330',
          }}
        >
          {title}
        </span>
      </div>
      <div style={{ paddingLeft: '36px' }}>{children}</div>
    </div>
  );
}

/**
 * First-run setup -- one thing the merchant has to do for the app to work
 * (turn on the theme embed) and one thing worth checking (how they show up
 * on Google). Not a dismissible banner. onClose and "Remind me later" hide
 * it for the session; "I've done this" marks it permanently done.
 */
export function OnboardingModal({
  open,
  domain,
  onDone,
  onLater,
}: {
  open: boolean;
  domain: string;
  onDone: () => void;
  onLater: () => void;
}) {
  const shop = new URLSearchParams(window.location.search).get('shop') || '';
  // Exact URL shape from Shopify's docs — the shop's own myshopify domain,
  // not admin.shopify.com.
  const themeEditorUrl = shop
    ? `https://${shop}/admin/themes/current/editor` +
      `?context=apps&template=index&activateAppId=${APP_CLIENT_ID}/${TRACKER_BLOCK}`
    : '';

  // A new tab left the merchant with two windows to manage -- the theme
  // editor's own "back" button already returns to Admin (and this app) in
  // the same tab, so a second one is just something else to close. Navigate
  // the *same* window in place instead: `window.open(url, '_top')`, not a
  // plain `top.location.href =` assignment -- Shopify Admin's iframe
  // sandbox silently swallows a bare top-frame navigation (no error, no
  // effect), which is the same reason the OAuth entry flow uses this exact
  // call. `_top` is the documented way to actually leave the iframe.
  const openThemeEditor = () => {
    if (!themeEditorUrl) return;
    window.open(themeEditorUrl, '_top');
  };
  const bareDomain = domain.replace(/^https?:\/\//, '');
  const googleCheckUrl = bareDomain
    ? `https://www.google.com/search?q=${encodeURIComponent(`site:${bareDomain}`)}`
    : '';
  const sitemapUrl = domain ? `${domain}/sitemap.xml` : '';

  return (
    <Modal
      size="large"
      open={open}
      onClose={onLater}
      title={t('onboardingTitle')}
      primaryAction={{ content: t('onboardingDone'), onAction: onDone }}
      secondaryActions={[{ content: t('onboardingLater'), onAction: onLater }]}
    >
      <Modal.Section>
        <BlockStack gap="400">
          <Step n={1} title={t('onboardingEmbedTitle')}>
            <BlockStack gap="300">
              <Text as="p" variant="bodyMd">
                {t('onboardingEmbedBody')}
              </Text>
              <InlineStack>
                <Button variant="primary" onClick={openThemeEditor} disabled={!themeEditorUrl}>
                  {t('onboardingEmbedButton')}
                </Button>
              </InlineStack>
            </BlockStack>
          </Step>

          <Step n={2} title={t('onboardingSeoTitle')}>
            <BlockStack gap="300">
              <Text as="p" variant="bodyMd">
                {t('onboardingGoogleBody')}
              </Text>
              <InlineStack gap="200">
                <Button url={googleCheckUrl || undefined} external disabled={!googleCheckUrl}>
                  {t('onboardingGoogleCheck')}
                </Button>
              </InlineStack>
              <Text as="p" variant="bodySm" tone="subdued">
                {t('onboardingGoogleCheckHint')}
              </Text>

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
                  {t('onboardingSearchConsoleToggle')}
                </summary>
                <div style={{ marginTop: '10px' }}>
                  <ol
                    style={{
                      margin: 0,
                      paddingLeft: '20px',
                      display: 'flex',
                      flexDirection: 'column',
                      gap: '6px',
                    }}
                  >
                    <li>
                      <Text as="span" variant="bodyMd">
                        {t('visibilityStep1')}
                      </Text>
                    </li>
                    <li>
                      <Text as="span" variant="bodyMd">
                        {domain ? t('visibilityStep2', { domain }) : t('visibilityStep2Generic')}
                      </Text>
                    </li>
                    <li>
                      <Text as="span" variant="bodyMd">
                        {t('visibilityStep3')}
                      </Text>
                    </li>
                    <li>
                      <Text as="span" variant="bodyMd">
                        {sitemapUrl
                          ? t('visibilityStep4', { sitemapUrl })
                          : t('visibilityStep4Generic')}
                      </Text>
                    </li>
                  </ol>
                  <div style={{ marginTop: '10px' }}>
                    <Button url="https://search.google.com/search-console" external>
                      {t('visibilityOpenSearchConsole')}
                    </Button>
                  </div>
                </div>
              </details>
            </BlockStack>
          </Step>

          <Text as="p" variant="bodySm" tone="subdued">
            {t('onboardingAutomaticNote')}
          </Text>
        </BlockStack>
      </Modal.Section>
    </Modal>
  );
}
