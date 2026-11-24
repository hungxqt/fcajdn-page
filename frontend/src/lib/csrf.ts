//! In-memory CSRF synchronizer token manager (never persisted in Web Storage or JS cookies).

let cachedCsrfToken: string | null = null;
let csrfEpoch = 0;
let inFlightCsrfFetch: Promise<string> | null = null;
let inFlightEpoch = -1;

export function getCachedCsrfToken(): string | null {
  return cachedCsrfToken;
}

export function setCsrfToken(token: string | null): void {
  csrfEpoch += 1;
  cachedCsrfToken = token && token.trim().length > 0 ? token : null;
  inFlightCsrfFetch = null;
  inFlightEpoch = -1;
}

export function clearCsrfToken(): void {
  setCsrfToken(null);
}

/**
 * Ensures an in-memory CSRF token is available for state-changing API requests.
 * Concurrent callers share a single `GET /api/v1/auth/csrf` request; `epoch`
 * guards prevent a pre-login fetch from overwriting a freshly rotated login token.
 */
export async function ensureCsrfToken(forceRefresh = false): Promise<string> {
  if (!forceRefresh && cachedCsrfToken) {
    return cachedCsrfToken;
  }

  const currentEpoch = csrfEpoch;
  if (!forceRefresh && inFlightCsrfFetch && inFlightEpoch === currentEpoch) {
    return inFlightCsrfFetch;
  }

  const requestEpoch = forceRefresh ? (csrfEpoch += 1) : currentEpoch;
  if (forceRefresh) {
    cachedCsrfToken = null;
  }

  const run = (async (): Promise<string> => {
    const res = await fetch('/api/v1/auth/csrf', {
      method: 'GET',
      credentials: 'include',
      cache: 'no-store',
    });

    let body: unknown;
    try {
      body = await res.json();
    } catch {
      body = null;
    }

    if (!res.ok) {
      const code =
        body && typeof body === 'object' && 'error' in body && typeof body.error === 'string'
          ? body.error
          : 'csrf_fetch_failed';
      throw new Error(`CSRF initialization failed (${res.status}: ${code})`);
    }

    const token =
      body && typeof body === 'object' && 'csrf_token' in body && typeof body.csrf_token === 'string'
        ? body.csrf_token.trim()
        : '';

    if (!token) {
      throw new Error('CSRF initialization response omitted csrf_token');
    }

    if (csrfEpoch === requestEpoch) {
      cachedCsrfToken = token;
    }
    return token;
  })().finally(() => {
    if (inFlightEpoch === requestEpoch) {
      inFlightCsrfFetch = null;
      inFlightEpoch = -1;
    }
  });

  inFlightEpoch = requestEpoch;
  inFlightCsrfFetch = run;
  return run;
}
