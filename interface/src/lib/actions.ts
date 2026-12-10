import { authenticatedFetch } from './authenticatedFetch';

const DAEMON_URL = import.meta.env.VITE_DAEMON_URL || 'http://localhost:8080';

/** POST an action ({ type, target, value, ... }) to the daemon. */
export function postAction(body: unknown) {
  return authenticatedFetch(`${DAEMON_URL}/app/actions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}
