import { useEffect, useState } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

// Real product titles from this shop's catalog, fetched through the daemon
// (GET /app/products), which is the only place that ever holds the shop's
// Admin API access token. The browser never talks to Shopify's Admin
// GraphQL API directly -- App Bridge session tokens authenticate this
// request to *our* backend, not to Shopify's API.
//
// Fetched once on mount rather than polled: product titles don't change on
// a per-second cadence like telemetry does, and this is only used to seed
// ticker message templates, not to detect live catalog edits.
export const useShopProducts = (): string[] => {
  const [titles, setTitles] = useState<string[]>([]);

  useEffect(() => {
    let isActive = true;

    const fetchProducts = async () => {
      try {
        const response = await authenticatedFetch(`${DAEMON_URL}/app/products`, { cache: 'no-store' });
        if (!response.ok) return;
        const data = await response.json();
        if (isActive && Array.isArray(data.titles)) {
          setTitles(data.titles.filter((t: unknown): t is string => typeof t === 'string'));
        }
      } catch (e) {
        // Outside Shopify Admin (e.g. `npm run dev` standalone), or the shop
        // hasn't granted read_products yet -- the ticker just falls back to
        // its generic message templates rather than erroring the page.
        console.error('GaugeData: failed to load product titles', e);
      }
    };

    fetchProducts();
    return () => {
      isActive = false;
    };
  }, []);

  return titles;
};
