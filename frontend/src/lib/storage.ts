//! Legacy browser token storage cleanup. Authentication now relies exclusively on
//! backend-managed HttpOnly cookies; no access token, refresh token, or session secret
//! is ever read from or written to Web Storage.

const LEGACY_TOKEN_KEY = 'eventhub_access_token';
const LEGACY_EXPIRES_KEY = 'eventhub_token_expires_at';

export function purgeLegacyAuthStorage(): void {
  try {
    window.sessionStorage.removeItem(LEGACY_TOKEN_KEY);
    window.sessionStorage.removeItem(LEGACY_EXPIRES_KEY);
    window.localStorage.removeItem(LEGACY_TOKEN_KEY);
    window.localStorage.removeItem(LEGACY_EXPIRES_KEY);
  } catch {
    // Storage may be unavailable in restricted contexts.
  }
}
