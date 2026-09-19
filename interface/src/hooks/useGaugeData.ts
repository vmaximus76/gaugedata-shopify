import { useState, useEffect, useRef } from 'react';
import { authenticatedFetch } from '../lib/authenticatedFetch';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

export interface GaugePacket {
  magic: number;
  eventId: string;
  timestamp: string;
  payload: Uint8Array;
  checksum: number;
}

export const useGaugeData = () => {
  const [packet, setPacket] = useState<GaugePacket | null>(null);
  const isFetching = useRef(false);

  useEffect(() => {
    let isActive = true;

    const poll = async () => {
      if (!isActive || isFetching.current) return;
      isFetching.current = true;

      try {
        const response = await authenticatedFetch(`${DAEMON_URL}/app/telemetry`, { cache: 'no-store' });
        if (response.ok) {
          const buffer = await response.arrayBuffer();
          if (buffer.byteLength >= 64) {
            const view = new DataView(buffer);
            setPacket({
              magic: view.getUint32(0, true),
              eventId: view.getBigUint64(4, true).toString(),
              timestamp: view.getBigUint64(12, true).toString(),
              payload: new Uint8Array(buffer, 20, 40),
              checksum: view.getUint32(60, true),
            });
          }
        }
        // A non-ok response (401 outside Shopify Admin, 404 with no events
        // yet) just means "nothing to show" -- not an error worth logging.
      } catch (e) {
        console.error('GaugeData: connection to daemon lost', e);
      } finally {
        isFetching.current = false;
      }
    };

    poll();
    // Admin dashboard "recent activity" display, not the storefront's
    // real-time overlay -- a slow poll keeps this cheap and avoids
    // amplifying App Bridge session-token overhead across many requests/sec.
    const interval = setInterval(poll, 2000);

    return () => {
      isActive = false;
      clearInterval(interval);
    };
  }, []);

  return packet;
};
