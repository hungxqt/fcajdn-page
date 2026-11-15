const TOKEN_KEY = 'eventhub_access_token';
const EXPIRES_KEY = 'eventhub_token_expires_at';

export interface StoredSession {
  accessToken: string;
  expiresAtMs: number;
}

/**
 * Persists only the short-lived bearer token and its expiration timestamp in
 * sessionStorage. User profile data remains strictly in React memory.
 */
export function saveSession(accessToken: string, expiresInSeconds: number): void {
  const expiresAtMs = Date.now() + Math.max(0, expiresInSeconds) * 1000;
  try {
    window.sessionStorage.setItem(TOKEN_KEY, accessToken);
    window.sessionStorage.setItem(EXPIRES_KEY, String(expiresAtMs));
  } catch {
    // Ignore storage unavailability in restricted browsing contexts.
  }
}

export function loadSession(): StoredSession | null {
  try {
    const accessToken = window.sessionStorage.getItem(TOKEN_KEY);
    const rawExpires = window.sessionStorage.getItem(EXPIRES_KEY);
    if (!accessToken || !rawExpires) {
      return null;
    }
    const expiresAtMs = Number(rawExpires);
    if (!Number.isFinite(expiresAtMs) || Date.now() >= expiresAtMs) {
      clearSession();
      return null;
    }
    return { accessToken, expiresAtMs };
  } catch {
    return null;
  }
}

export function getAccessToken(): string | null {
  return loadSession()?.accessToken ?? null;
}

export function clearSession(): void {
  try {
    window.sessionStorage.removeItem(TOKEN_KEY);
    window.sessionStorage.removeItem(EXPIRES_KEY);
  } catch {
    // Ignore storage errors.
  }
}
