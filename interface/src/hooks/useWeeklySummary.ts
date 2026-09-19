import { useCallback, useEffect, useState } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';
import type { WeeklySummary } from '../components/WeeklySummaryCard';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

const EMPTY: WeeklySummary = {
  since: 0,
  visitors: 0,
  views: 0,
  cartAdds: 0,
  checkoutStarts: 0,
  checkoutErrors: 0,
  topPages: [],
  topItems: [],
  events: [],
};

/** Shared weekly summary: both the summary card and the Act panel read it. */
export const useWeeklySummary = (): { summary: WeeklySummary; loaded: boolean } => {
  const [summary, setSummary] = useState<WeeklySummary>(EMPTY);
  const [loaded, setLoaded] = useState(false);

  const load = useCallback(async () => {
    try {
      const res = await authenticatedFetch(`${DAEMON_URL}/app/summary`, { cache: 'no-store' });
      if (res.ok) setSummary(await res.json());
    } catch {
      /* keep last known summary */
    } finally {
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    load();
    const t = setInterval(load, 30_000);
    return () => clearInterval(t);
  }, [load]);

  return { summary, loaded };
};
