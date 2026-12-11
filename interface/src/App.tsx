import { lazy, Suspense, useMemo, useState } from 'react';
import { Page, Banner, Tabs, Button, Popover, ActionList, Spinner } from '@shopify/polaris';
import { Routes, Route, useNavigate, useLocation } from 'react-router-dom';
import { useLiveMetrics } from './hooks/useLiveMetrics';
import { useSettings, useShopDomain, useAlerts } from './hooks/useControl';
import { useEnsureInstalled } from './hooks/useEnsureInstalled';
import { MetricRow } from './components/MetricRow';
import { OnboardingModal } from './components/OnboardingModal';
import { ErrorBoundary } from './components/ErrorBoundary';
import { ScoutAlertModal } from './components/ScoutAlertModal';
import { PageTour, runTour, type TourPage } from './components/GuidedTour';
import { NowPage } from './pages/NowPage';
// The Now screen is the landing page -- eager. The others load on first
// visit, so they're off the initial bundle.
const ScoutPage = lazy(() => import('./pages/ScoutPage').then((m) => ({ default: m.ScoutPage })));
const RealTimeActionPage = lazy(() =>
  import('./pages/RealTimeActionPage').then((m) => ({ default: m.RealTimeActionPage })),
);
const PlanPage = lazy(() => import('./pages/PlanPage').then((m) => ({ default: m.PlanPage })));
import { exportActivityCsv, downloadSpeedHealthSummary } from './lib/exportReport';
import logoUrl from './assets/gaugedata-logo.svg';
import { C } from './theme';
import { t } from './i18n';

const NAV = [
  { path: '/', key: 'navNow' },
  { path: '/scout', key: 'navScout' },
  { path: '/action', key: 'navAction' },
  { path: '/plan', key: 'navPlan' },
] as const;

const tourForPath = (path: string): TourPage | null =>
  path === '/' ? 'now' : path === '/scout' ? 'scout' : path === '/action' ? 'action' : null;

export default function App() {
  const install = useEnsureInstalled();
  const metrics = useLiveMetrics();
  const navigate = useNavigate();
  const location = useLocation();

  const [exportOpen, setExportOpen] = useState(false);

  // First-run onboarding: a real modal, not a dismissible banner -- see
  // OnboardingModal's own comment for why. "Remind me later" and closing
  // the modal both only hide it for this session (sessionDismissed);
  // only the explicit "I've done this" persists searchConsoleOnboarded.
  const { settings, loaded: settingsLoaded, toggle } = useSettings();
  const { domain } = useShopDomain();
  const { alerts } = useAlerts('pending');
  const [sessionDismissed, setSessionDismissed] = useState(false);
  const showOnboarding = settingsLoaded && !settings.searchConsoleOnboarded && !sessionDismissed;

  const selectedTab = useMemo(() => {
    const i = NAV.findIndex((n) => n.path === location.pathname);
    return i < 0 ? 0 : i;
  }, [location.pathname]);

  const currentTour = tourForPath(location.pathname);

  // <s-app-nav>/<s-link>: the current, documented nav component
  // (shopify.dev/docs/api/app-home/latest/app-bridge-web-components/app-nav).
  // Needs polaris.js loaded before app-bridge.js in index.html or these
  // never register as custom elements -- confirmed by a Shopify developer:
  // community.shopify.dev/t/order-of-polaris-app-bridge-scripts-loading-
  // on-the-page/33012. <s-link> takes a plain href, not React Router's
  // <Link>. Rendered unconditionally, even during the install-check
  // spinner below: Admin appears to scan the iframe for <s-app-nav> once,
  // early in its own load sequence, and if this element isn't in the DOM
  // yet at that moment (which it never was -- it only used to mount once
  // useEnsureInstalled resolved to 'ready') Admin misses it for that iframe
  // instance, and the sidebar submenu stays empty until something forces
  // Admin to reload the iframe fresh. The in-app <Tabs> further down still
  // does real client-side navigation via `navigate()`; this menu only needs
  // to mirror the same paths for Admin's sidebar.
  //
  // Hrefs are under /embed: Admin resolves these relative paths against
  // application_url's origin (api.gaugedata.app), not this dashboard's own
  // domain -- and the daemon's own "/" and "/scout" are already other
  // content. The daemon reverse-proxies /embed/* straight through to this
  // dashboard (router.rs), so BrowserRouter carries a matching basename.
  const navMenu = (
    <s-app-nav>
      <s-link href="/embed" rel="home">
        {t('navNow')}
      </s-link>
      <s-link href="/embed/scout">{t('navScout')}</s-link>
      <s-link href="/embed/action">{t('navAction')}</s-link>
      <s-link href="/embed/plan">{t('navPlan')}</s-link>
    </s-app-nav>
  );

  // Brand-new install: OAuth hasn't run yet. useEnsureInstalled is sending
  // the top window to the grant flow -- show nothing but a spinner meanwhile
  // so no half-app flashes before the redirect. This used to be a second,
  // separate top-level `return` -- which meant React tore down and rebuilt
  // the *entire* tree (navMenu included) the moment `install` flipped from
  // 'checking'/'redirecting' to ready, unmounting and remounting
  // <s-app-nav> every single load. Keeping one stable return with the
  // body swapped out inside it means <s-app-nav> is the same element the
  // whole time and never gets torn down.
  const checking = install === 'checking' || install === 'redirecting';

  return (
    <>
      {navMenu}

      {checking ? (
        <Page>
          <div style={{ display: 'flex', justifyContent: 'center', padding: '80px 0' }}>
            <Spinner accessibilityLabel={t('connecting')} size="large" />
          </div>
        </Page>
      ) : (
        <>
          <OnboardingModal
            open={showOnboarding}
            domain={domain}
            onDone={() => toggle('search_console_onboarded', true)}
            onLater={() => setSessionDismissed(true)}
          />

          {/* A centred pop-up for whatever Live Scout flagged -- shown once a
              session so it isn't missed, then click-off. Held behind onboarding
              and the data-less preview state. */}
          <ScoutAlertModal
            alerts={alerts}
            hold={showOnboarding || !settingsLoaded || metrics.mode === 'preview'}
          />

          {/* First-visit tour for whichever page is open -- held until the
              search-console modal is gone and we're past the data-less preview
              state. Each page has its own one-time run. */}
          {currentTour && (
            <PageTour
              page={currentTour}
              ready={settingsLoaded && !showOnboarding && metrics.mode !== 'preview'}
            />
          )}

          {/* The admin title bar shows the brand name, not the active section —
              the in-app <Tabs> below already labels the current page. */}
          <ui-title-bar title="GaugeData" />

          <Page>
        <div className="gd-header">
          <img src={logoUrl} alt="GaugeData" className="gd-logo" />
          <p className="gd-tagline" style={{ color: C.blue }}>
            <span style={{ color: C.purple }}>{t('taglineAccent')}</span> {t('taglineLine1')}
            <br />
            {(() => {
              const [first, ...rest] = t('taglineLine2').split(' ');
              return rest.length ? (
                <>
                  {first} <span style={{ color: C.purple }}>{rest.join(' ')}</span>
                </>
              ) : (
                <span style={{ color: C.purple }}>{first}</span>
              );
            })()}
          </p>
        </div>

        {metrics.mode === 'preview' && (
          <div style={{ marginBottom: '12px' }}>
            <Banner tone="info" title={t('previewTitle')}>
              {t('previewBody')}
            </Banner>
          </div>
        )}

        <div style={{ marginBottom: '12px' }} data-tour="gauges">
          <MetricRow metrics={metrics} />
        </div>

        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '16px',
            marginBottom: '12px',
          }}
        >
          <div style={{ flex: '1 1 auto', minWidth: 0 }} data-tour="tabs">
            <Tabs
              tabs={NAV.map((n) => ({
                id: n.path,
                content: t(n.key),
                badge: n.path === '/scout' && alerts.length ? String(alerts.length) : undefined,
              }))}
              selected={selectedTab}
              onSelect={(i) => navigate(NAV[i].path)}
            />
          </div>
          <div style={{ flex: '0 0 auto', display: 'flex', alignItems: 'center', gap: '8px' }}>
            {currentTour && (
              <button
                onClick={() => runTour(currentTour)}
                style={{
                  all: 'unset',
                  cursor: 'pointer',
                  fontSize: '12.5px',
                  fontWeight: 600,
                  color: C.blue,
                  whiteSpace: 'nowrap',
                }}
              >
                {t('tourReplay')}
              </button>
            )}
            <Popover
              active={exportOpen}
              onClose={() => setExportOpen(false)}
              preferredAlignment="right"
              activator={
                <span data-tour="export">
                  <Button disclosure onClick={() => setExportOpen((o) => !o)}>
                    {t('exportMenu')}
                  </Button>
                </span>
              }
            >
              <ActionList
                items={[
                  {
                    content: t('exportSpeedPdf'),
                    onAction: () => {
                      setExportOpen(false);
                      downloadSpeedHealthSummary(metrics);
                    },
                  },
                  {
                    content: t('exportActivityCsv'),
                    onAction: () => {
                      setExportOpen(false);
                      exportActivityCsv(metrics.broadcasts);
                    },
                  },
                ]}
              />
            </Popover>
          </div>
        </div>

        <ErrorBoundary key={location.pathname}>
          <Suspense
            fallback={
              <div style={{ display: 'flex', justifyContent: 'center', padding: '48px 0' }}>
                <Spinner accessibilityLabel={t('connecting')} size="large" />
              </div>
            }
          >
            <Routes>
              <Route path="/" element={<NowPage />} />
              <Route path="/scout" element={<ScoutPage />} />
              <Route path="/action" element={<RealTimeActionPage />} />
              <Route path="/plan" element={<PlanPage />} />
              <Route path="*" element={<NowPage />} />
            </Routes>
          </Suspense>
        </ErrorBoundary>
          </Page>
        </>
      )}
    </>
  );
}
