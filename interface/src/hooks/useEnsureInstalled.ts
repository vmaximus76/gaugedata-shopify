import { useEffect, useState } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';
const CONFIRMED_KEY = 'gd-installed';

export type InstallState = 'checking' | 'ready' | 'redirecting' | 'standalone';

const shopParam = () => new URLSearchParams(window.location.search).get('shop');

/** Once /app/installed confirms this shop in a session, later opens skip the
 *  gate and render straight away -- the common case, and what Web Vitals
 *  field data mostly measures. */
function initialState(): InstallState {
  const shop = shopParam();
  if (!shop) return 'standalone';
  try {
    if (sessionStorage.getItem(CONFIRMED_KEY) === shop) return 'ready';
  } catch {
    /* ignore */
  }
  return 'checking';
}

/**
 * Confirm OAuth has completed for this shop before treating the app as
 * usable. Shopify loads the dashboard for a brand-new install too -- valid
 * session token, no access token on file -- and in that case we bounce the
 * top window to `/auth/install` to run the grant.
 */
export function useEnsureInstalled(): InstallState {
  const [state, setState] = useState<InstallState>(initialState);

  useEffect(() => {
    const shop = shopParam();
    if (!shop) return;
    const host = new URLSearchParams(window.location.search).get('host');

    const toInstall = () => {
      setState('redirecting');
      const url =
        `${DAEMON_URL}/auth/install?shop=${encodeURIComponent(shop)}` +
        (host ? `&host=${encodeURIComponent(host)}` : '');
      // A plain `top.location.href =` assignment is a programmatic
      // cross-origin top-frame navigation with no user gesture behind it --
      // Shopify Admin's iframe sandbox silently swallows that (no error,
      // no navigation), which is why the app sat on this spinner forever
      // during Shopify's review instead of ever reaching OAuth.
      // `window.open(url, '_top')` is the documented workaround and is not
      // subject to the same restriction.
      if (window.top && window.top !== window.self) {
        window.open(url, '_top');
      } else {
        window.location.href = url;
      }
    };

    let alive = true;
    // Only gate the render (spinner) on the *first* confirmation of a
    // session. If it stalls, a Shopify-launched load still needs OAuth.
    const gating = state === 'checking';
    const timeout = gating
      ? window.setTimeout(() => {
          if (alive) toInstall();
        }, 6000)
      : undefined;

    (async () => {
      try {
        const res = await authenticatedFetch(`${DAEMON_URL}/app/installed`, { cache: 'no-store' });
        if (timeout) window.clearTimeout(timeout);
        if (!alive) return;
        if (res.ok) {
          const body = (await res.json().catch(() => null)) as { installed?: boolean } | null;
          if (body?.installed === false) {
            toInstall();
            return;
          }
          try {
            sessionStorage.setItem(CONFIRMED_KEY, shop);
          } catch {
            /* ignore */
          }
          setState('ready');
        } else if (gating) {
          // First load, launched by Shopify, can't authenticate -> almost
          // always a new install whose OAuth hasn't run.
          toInstall();
        }
      } catch {
        if (timeout) window.clearTimeout(timeout);
        if (alive && gating) toInstall();
      }
    })();

    return () => {
      alive = false;
      if (timeout) window.clearTimeout(timeout);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return state;
}
