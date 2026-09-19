import { t } from '../i18n';

/** "just now" / "3 min ago" / "2 hr ago" -- shared by every live feed row. */
export const ago = (ms: number): string => {
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 45) return t('timeJustNow');
  const m = Math.round(s / 60);
  if (m < 60) return t('timeMinAgo', { n: m });
  return t('timeHourAgo', { n: Math.round(m / 60) });
};
