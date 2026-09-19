import { useCallback, useEffect, useState } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

// ---------------------------------------------------------------------------
// Permission Registry
// ---------------------------------------------------------------------------

export interface StoreSettings {
  autonomousSeoUpdate: boolean;
  autonomousFillSeo: boolean;
  autonomousFillAlt: boolean;
  scoutCheckLinks: boolean;
  searchConsoleOnboarded: boolean;
}

export type SettingKey =
  | 'autonomous_seo_update'
  | 'autonomous_fill_seo'
  | 'autonomous_fill_alt'
  | 'scout_check_links'
  | 'search_console_onboarded';

const DEFAULT_SETTINGS: StoreSettings = {
  autonomousSeoUpdate: false,
  autonomousFillSeo: false,
  autonomousFillAlt: false,
  scoutCheckLinks: false,
  searchConsoleOnboarded: false,
};

// The daemon serializes StoreSettings with serde's default snake_case, so
// map it to the camelCase the UI uses.
const fromWire = (w: Record<string, unknown>): StoreSettings => ({
  autonomousSeoUpdate: !!w.autonomous_seo_update,
  autonomousFillSeo: !!w.autonomous_fill_seo,
  autonomousFillAlt: !!w.autonomous_fill_alt,
  scoutCheckLinks: !!w.scout_check_links,
  searchConsoleOnboarded: !!w.search_console_onboarded,
});

export function useSettings() {
  const [settings, setSettings] = useState<StoreSettings>(DEFAULT_SETTINGS);
  const [loaded, setLoaded] = useState(false);
  const [saving, setSaving] = useState<SettingKey | null>(null);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const res = await authenticatedFetch(`${DAEMON_URL}/app/settings`, { cache: 'no-store' });
        if (res.ok && alive) setSettings(fromWire(await res.json()));
      } catch {
        /* keep defaults */
      } finally {
        if (alive) setLoaded(true);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  const toggle = useCallback(
    async (key: SettingKey, value: boolean) => {
      setSaving(key);
      // Optimistic: reflect the flip immediately, reconcile with the server
      // response, roll back if the call fails.
      const camel = ({
        autonomous_seo_update: 'autonomousSeoUpdate',
        autonomous_fill_seo: 'autonomousFillSeo',
        autonomous_fill_alt: 'autonomousFillAlt',
        scout_check_links: 'scoutCheckLinks',
        search_console_onboarded: 'searchConsoleOnboarded',
      } as const)[key];
      const prev = settings;
      setSettings((s) => ({ ...s, [camel]: value }));
      try {
        const res = await authenticatedFetch(`${DAEMON_URL}/app/settings`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ key, value }),
        });
        if (res.ok) setSettings(fromWire(await res.json()));
        else setSettings(prev);
      } catch {
        setSettings(prev);
      } finally {
        setSaving(null);
      }
    },
    [settings],
  );

  return { settings, loaded, saving, toggle };
}

// ---------------------------------------------------------------------------
// Scout alert feed
// ---------------------------------------------------------------------------

export interface Alert {
  id: number;
  sessionId: string | null;
  severity: 'low' | 'medium' | 'high' | 'critical';
  alertType: string;
  title: string;
  detail: string;
  recommendedActionJson: string;
  status: string;
  createdAt: number;
}

const ALERTS_POLL_MS = 15_000;
// The daemon caches/dedupes its own analysis for 10 min server-side
// (INSIGHT_TTL in actions.rs) -- polling faster than that would just hit
// the cache, so this stays well above it rather than matching the alert
// feed's own 15s poll.
const INSIGHT_TRIGGER_MS = 11 * 60_000;

/** Nothing shows up in the Scout feed on its own -- `/app/insights` is the
 * call that actually runs the analysis (AI or rule-based) and persists any
 * findings as pending alerts. This just fires it periodically so the Scout
 * tab keeps finding things while it's open; `useAlerts` is what displays
 * whatever it persists. */
export function useTriggerInsights() {
  useEffect(() => {
    let alive = true;
    const run = () => {
      authenticatedFetch(`${DAEMON_URL}/app/insights`, { cache: 'no-store' }).catch(() => {
        /* best-effort -- a missed analysis pass just means try again next interval */
      });
    };
    run();
    const id = setInterval(() => alive && run(), INSIGHT_TRIGGER_MS);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, []);
}

export function useAlerts(status: 'pending' | 'approved' | 'dismissed' | 'executed' = 'pending') {
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState<number | null>(null);

  const refresh = useCallback(async () => {
    try {
      const res = await authenticatedFetch(`${DAEMON_URL}/app/alerts?status=${status}`, {
        cache: 'no-store',
      });
      if (res.ok) setAlerts(await res.json());
    } catch {
      /* keep */
    } finally {
      setLoaded(true);
    }
  }, [status]);

  useEffect(() => {
    refresh();
    const id = setInterval(refresh, ALERTS_POLL_MS);
    return () => clearInterval(id);
  }, [refresh]);

  const decide = useCallback(
    async (id: number, decision: 'approve' | 'dismiss') => {
      setBusy(id);
      // Optimistic: drop it from the pending list immediately.
      setAlerts((prev) => prev.filter((a) => a.id !== id));
      try {
        await authenticatedFetch(`${DAEMON_URL}/app/alerts/act`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ id, decision }),
        });
      } catch {
        refresh(); // put it back if the call failed
      } finally {
        setBusy(null);
      }
    },
    [refresh],
  );

  return { alerts, loaded, busy, decide, refresh };
}

// ---------------------------------------------------------------------------
// Audit log
// ---------------------------------------------------------------------------

export interface AuditEntry {
  id: number;
  actor: string;
  action: string;
  reason: string | null;
  payloadJson: string | null;
  createdAt: number;
}

export function useAudit(limit = 100) {
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const res = await authenticatedFetch(`${DAEMON_URL}/app/audit?limit=${limit}`, {
          cache: 'no-store',
        });
        if (res.ok && alive) setEntries(await res.json());
      } catch {
        /* keep */
      } finally {
        if (alive) setLoaded(true);
      }
    })();
    return () => {
      alive = false;
    };
  }, [limit]);

  return { entries, loaded };
}

// ---------------------------------------------------------------------------
// Live Discount status (Now screen's at-a-glance card)
// ---------------------------------------------------------------------------

export interface LiveDiscount {
  active: boolean;
  headline: string;
  discount: string;
  expiresAt: number;
  targetPath: string | null;
}

const DISCOUNT_POLL_MS = 15_000;

/** The shop's currently-running "Live Discount" special, if any -- reads
 * the same special_offers row the storefront banner does, just through
 * the session-token-authenticated side for the merchant dashboard. */
export function useLiveDiscount() {
  const [discount, setDiscount] = useState<LiveDiscount>({
    active: false,
    headline: '',
    discount: '',
    expiresAt: 0,
    targetPath: null,
  });
  const [loaded, setLoaded] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const res = await authenticatedFetch(`${DAEMON_URL}/app/discount`, { cache: 'no-store' });
      if (res.ok) setDiscount(await res.json());
    } catch {
      /* keep whatever we have */
    } finally {
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    refresh();
    const id = setInterval(refresh, DISCOUNT_POLL_MS);
    return () => clearInterval(id);
  }, [refresh]);

  return { discount, loaded, refresh };
}

// ---------------------------------------------------------------------------
// Shop domain (for building real links -- the Visibility page's "check
// yourself on Google" search, among others)
// ---------------------------------------------------------------------------

/** The shop's real public storefront domain -- their custom domain if
 * they've set one, otherwise their .myshopify.com handle. One-shot fetch:
 * a store's domain essentially never changes mid-session. */
export function useShopDomain() {
  const [domain, setDomain] = useState('');
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const res = await authenticatedFetch(`${DAEMON_URL}/app/shop`, { cache: 'no-store' });
        if (res.ok && alive) {
          const data = await res.json();
          setDomain(data.domain || '');
        }
      } catch {
        /* keep empty -- callers should handle a blank domain gracefully */
      } finally {
        if (alive) setLoaded(true);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  return { domain, loaded };
}
