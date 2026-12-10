import { t } from '../i18n';

/** "just now" / "3 min ago" / "2 hr ago" -- shared by every live feed row. */
export const ago = (ms: number): string => {
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 45) return t('timeJustNow');
  const m = Math.round(s / 60);
  if (m < 60) return t('timeMinAgo', { n: m });
  return t('timeHourAgo', { n: Math.round(m / 60) });
};

export const when = (ms: number) =>
  ms
    ? new Date(ms).toLocaleString('en-US', {
        month: 'short',
        day: 'numeric',
        hour: 'numeric',
        minute: '2-digit',
        hour12: true,
      })
    : '';
