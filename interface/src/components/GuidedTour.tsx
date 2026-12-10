import { t } from '../i18n';

export type TourPage = 'now' | 'scout' | 'action';


// driver.js (~5KB + its CSS) is only needed when a tour actually runs --
// keep it off the initial bundle, load it on first use.
type DriveStep = { element: string; popover: Record<string, unknown> };

type Side = 'top' | 'bottom' | 'left' | 'right';
const s = (element: string, titleKey: string, bodyKey: string, side: Side = 'bottom'): DriveStep => ({
  element,
  popover: { title: t(titleKey as never), description: t(bodyKey as never), side, align: 'start' },
});

const TOURS: Record<TourPage, () => DriveStep[]> = {
  now: () => [
    s('[data-tour="gauges"]', 'tourGaugesTitle', 'tourGaugesBody'),
    s('[data-tour="tabs"]', 'tourTabsTitle', 'tourTabsBody'),
    s('[data-tour="today"]', 'tourTodayTitle', 'tourTodayBody'),
    s('[data-tour="live"]', 'tourLiveTitle', 'tourLiveBody', 'top'),
    s('[data-tour="export"]', 'tourExportTitle', 'tourExportBody'),
  ],
  scout: () => [
    s('[data-tour="scout-review"]', 'tourScoutReviewTitle', 'tourScoutReviewBody'),
    s('[data-tour="scout-actions"]', 'tourScoutActionsTitle', 'tourScoutActionsBody', 'top'),
    s('[data-tour="scout-refresh"]', 'tourRtaRefreshTitle', 'tourRtaRefreshBody', 'top'),
  ],
  action: () => [
    s('[data-tour="rta-special"]', 'tourRtaSpecialTitle', 'tourRtaSpecialBody'),
    s('[data-tour="rta-log"]', 'tourRtaLogTitle', 'tourRtaLogBody', 'top'),
  ],
};

/** Steps whose anchor is actually on the page right now. */
function liveSteps(page: TourPage): DriveStep[] {
  return TOURS[page]().filter((step) => document.querySelector(step.element as string));
}

async function drive(page: TourPage) {
  const steps = liveSteps(page);
  if (steps.length === 0) return;
  const [{ driver }] = await Promise.all([
    import('driver.js'),
    import('driver.js/dist/driver.css'),
  ]);
  driver({
    showProgress: true,
    allowClose: true,
    overlayColor: 'rgba(20,18,32,0.55)',
    stagePadding: 6,
    stageRadius: 10,
    popoverClass: 'gd-tour',
    nextBtnText: t('tourNext'),
    prevBtnText: t('tourBack'),
    doneBtnText: t('tourDone'),
    progressText: '{{current}} / {{total}}',
    steps,
  }).drive();
}

/** Replay a page's tour on demand (the "Take the tour" link). */
export function runTour(page: TourPage) {
  drive(page);
}

/**
 * The tour is manual only -- it runs when someone clicks "Take the tour",
 * never on its own.
 *
 * It used to start itself on a first visit. That meant a walkthrough seizing
 * the screen seconds after install, competing with onboarding for the same
 * moment and standing between a merchant and the app they just installed.
 * `runTour` is still exported and the button is still there, so nothing is
 * lost for anyone who wants it.
 */
export function PageTour(_: { page: TourPage; ready: boolean }) {
  return null;
}
