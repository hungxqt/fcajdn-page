/**
 * The member a Google re-authentication of this tab is for, kept across the Google redirect.
 *
 * When the account has 2FA, Google returns to `/accounts/add?mfa=pending` and the second factor
 * must repeat `reauth_account_id` (ADR-multi-account 3.5.1): without it the server treats the
 * step as a new account and refuses it in a full account list. The redirect is a full page
 * navigation, so only this tab's `sessionStorage` keeps the value. It holds the member pid and a
 * timestamp, nothing token-like, and is removed as soon as it is read.
 */
const KEY = 'fcaj:google-reauth-account';
/** Longer than the Google round trip plus the 2FA step, short enough to never go stale. */
const MAX_AGE_MS = 15 * 60 * 1000;
const CANONICAL_UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

/** Remembers `accountId` for a Google re-auth start, or forgets any earlier one (`null`). */
export function rememberGoogleReauthTarget(accountId: string | null | undefined): void {
  try {
    if (accountId && CANONICAL_UUID.test(accountId)) {
      window.sessionStorage.setItem(KEY, JSON.stringify({ accountId, at: Date.now() }));
    } else {
      window.sessionStorage.removeItem(KEY);
    }
  } catch {
    // Storage may be unavailable; the 2FA step then runs as a plain add.
  }
}

/** The remembered member pid when it is fresh (read only; see `forgetGoogleReauthTarget`). */
export function readGoogleReauthTarget(): string | null {
  try {
    const raw = window.sessionStorage.getItem(KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    const { accountId, at } = parsed as { accountId?: unknown; at?: unknown };
    const age = typeof at === 'number' ? Date.now() - at : Number.NaN;
    if (!(age >= 0 && age <= MAX_AGE_MS)) return null;
    return typeof accountId === 'string' && CANONICAL_UUID.test(accountId) ? accountId : null;
  } catch {
    return null;
  }
}

export function forgetGoogleReauthTarget(): void {
  rememberGoogleReauthTarget(null);
}
