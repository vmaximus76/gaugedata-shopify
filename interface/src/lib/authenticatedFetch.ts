// Wraps `fetch` with an App Bridge session-token bearer header, for calls
// from the embedded admin dashboard to the gaugedata daemon.
//
// App Bridge's CDN script (loaded in index.html) exposes a global `shopify`
// object with `idToken()`. Session tokens are short-lived (~1 minute) --
// this caches the raw token string for its validity window rather than
// fetching a fresh one on every call, but never reuses it past that window.

interface ShopifyGlobal {
  idToken: () => Promise<string>;
}

declare global {
  interface Window {
    shopify?: ShopifyGlobal;
  }
}

let cachedToken: { token: string; expiresAt: number } | null = null;

// Refresh a little before the real ~60s expiry to avoid a request landing
// right on the edge and getting rejected by the daemon's own exp check.
const TOKEN_LIFETIME_MS = 40_000;

async function getSessionToken(): Promise<string | null> {
  if (typeof window === 'undefined' || !window.shopify?.idToken) {
    // Not running inside Shopify Admin -- e.g. `npm run dev` outside the
    // embedded iframe. No session token is available; callers should treat
    // a null token as "this request will be unauthenticated" rather than
    // throwing, so local development doesn't hard-crash the dashboard.
    return null;
  }

  const now = Date.now();
  if (cachedToken && cachedToken.expiresAt > now) {
    return cachedToken.token;
  }

  const token = await window.shopify.idToken();
  cachedToken = { token, expiresAt: now + TOKEN_LIFETIME_MS };
  return token;
}

export async function authenticatedFetch(input: string, init: RequestInit = {}): Promise<Response> {
  const token = await getSessionToken();
  const headers = new Headers(init.headers);
  if (token) {
    headers.set('Authorization', `Bearer ${token}`);
  }
  const response = await fetch(input, { ...init, headers });

  // A 401 means the token we sent was stale (App Bridge rotates them every
  // ~60s). Drop the cache and retry once with a freshly minted token so a
  // race at the expiry boundary doesn't surface as a failed request.
  if (response.status === 401 && token) {
    cachedToken = null;
    const fresh = await getSessionToken();
    if (fresh && fresh !== token) {
      const retryHeaders = new Headers(init.headers);
      retryHeaders.set('Authorization', `Bearer ${fresh}`);
      return fetch(input, { ...init, headers: retryHeaders });
    }
  }
  return response;
}
