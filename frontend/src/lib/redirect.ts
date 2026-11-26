/** Where sign-in goes when no safe return path was given. */
export const DEFAULT_AFTER_LOGIN_PATH = '/events';

/** Pages of the sign-in flow: a guest there keeps the `next` it already carries. */
const AUTH_FLOW_PATHS = new Set([
  '/login',
  '/register',
  '/verify-email',
  '/forgot-password',
  '/reset-password',
  '/unsubscribe',
  '/account-suspended',
]);

/** Pages that are never a return target: the sign-in flow and every page that consumes a token. */
const NON_RETURN_PATHS = new Set([...AUTH_FLOW_PATHS, '/me/email-change', '/me/email-ownership']);

/**
 * Allowed return targets, kept from main's former `LoginPage` sanitizer (PR #60). The backend
 * (`validate_safe_redirect_path`, `src/settings/oauth.rs`) allows a subset of these for the Google
 * OAuth `redirect_after`, so a target outside the backend list falls back to `/events` there.
 */
const ALLOWED_RETURN_EXACT = new Set([
  '/',
  '/events',
  '/calendar',
  '/topics',
  '/speaker-apply',
  '/my/events',
  '/my/registrations',
  '/my/submissions',
  '/my/engagement',
  '/me',
  '/notifications',
  '/settings/notifications',
  '/privacy',
  '/terms',
]);
const ALLOWED_RETURN_PREFIXES = ['/events/', '/me/', '/admin', '/my/'];

/** Query keys that carry secrets or auth state; stripped from every return path (any case). */
const SECRET_QUERY_KEYS = new Set(['token', 'code', 'state', 'mfa_challenge_token', 'oauth_error']);

/** Same limit as main's sanitizer and the backend `redirect_after` check. */
const MAX_RETURN_PATH_LENGTH = 256;

const REMEMBERED_KEY = 'fcaj:auth-return-path';
/** The remembered path outlives the verification e-mail round trip, but not much longer. */
const REMEMBERED_TTL_MS = 24 * 60 * 60 * 1000;

/**
 * Returns `raw` when it is a same-origin path (`/events/1?tab=x#y`), otherwise `null`.
 * Rejects absolute and protocol-relative URLs (`//evil`, `/\evil`), backslashes and control
 * characters, so a `next` value from the address bar can never send the user off-site.
 */
export function safeInternalPath(raw: unknown): string | null {
  if (typeof raw !== 'string' || raw.length > 2048) return null;
  if (!raw.startsWith('/') || raw.startsWith('//')) return null;
  if (raw.includes('\\')) return null;
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) return null;
  }
  try {
    const resolved = new URL(raw, 'https://same-origin.invalid');
    if (resolved.origin !== 'https://same-origin.invalid') return null;
  } catch {
    return null;
  }
  return raw;
}

/**
 * `raw` as a return target. On top of [`safeInternalPath`]:
 * - at most 256 characters (before and after cleaning), no `#`, `@` or `://`;
 * - the path must be on the allow-list (main's rule) and not a sign-in or token page;
 * - query keys `token`, `code`, `state`, `mfa_challenge_token` and `oauth_error` are removed.
 * Returns `null` when the path is refused. Every link and stored value built from a return path
 * goes through this, and so does the Google OAuth `redirect_after`.
 */
export function safeReturnPath(raw: unknown): string | null {
  if (typeof raw !== 'string' || raw.length > MAX_RETURN_PATH_LENGTH) return null;
  if (raw.includes('#') || raw.includes('@') || raw.includes('://')) return null;
  const internal = safeInternalPath(raw);
  if (!internal) return null;
  const url = new URL(internal, 'https://same-origin.invalid');
  const pathname = url.pathname.replace(/\/+$/, '').toLowerCase() || '/';
  if (NON_RETURN_PATHS.has(pathname)) return null;
  if (!ALLOWED_RETURN_EXACT.has(url.pathname) && !ALLOWED_RETURN_PREFIXES.some((prefix) => url.pathname.startsWith(prefix))) {
    return null;
  }
  for (const key of [...url.searchParams.keys()]) {
    if (SECRET_QUERY_KEYS.has(key.toLowerCase())) url.searchParams.delete(key);
  }
  const cleaned = safeInternalPath(`${url.pathname}${url.search}`);
  return cleaned && cleaned.length <= MAX_RETURN_PATH_LENGTH ? cleaned : null;
}

/** The `next` path of `search` (a `?a=b` string or `URLSearchParams`) as a safe return target. */
export function readNextParam(search: string | URLSearchParams): string | null {
  const params = typeof search === 'string' ? new URLSearchParams(search) : search;
  return safeReturnPath(params.get('next'));
}

/** `path` with `?next=` (or `&next=`) appended when `next` is a safe return target. */
export function withNextParam(path: string, next: string | null | undefined): string {
  const safe = safeReturnPath(next);
  if (!safe) return path;
  const separator = path.includes('?') ? '&' : '?';
  return `${path}${separator}next=${encodeURIComponent(safe)}`;
}

/** `/login?next=<path>` for a guest who should come back to `path` after signing in. */
export function loginPath(next: string | null | undefined): string {
  return withNextParam('/login', next);
}

/**
 * The path a guest on `pathname` + `search` should return to after signing in: the current page,
 * or the `next` it already carries when the page is part of the sign-in flow. A `token` query
 * parameter is never copied into the return path.
 */
export function authReturnPathFor(pathname: string, search: string): string | null {
  if (AUTH_FLOW_PATHS.has(pathname)) return readNextParam(search);
  return safeReturnPath(`${pathname}${search}`);
}

/**
 * Remember `path` across the e-mail verification round trip: the verification link is built by
 * the server and cannot carry `next`. Only a safe return path (no token) is stored.
 */
export function rememberAuthReturnPath(path: string | null | undefined): void {
  const safe = safeReturnPath(path);
  try {
    if (!safe) {
      window.localStorage.removeItem(REMEMBERED_KEY);
      return;
    }
    window.localStorage.setItem(REMEMBERED_KEY, JSON.stringify({ path: safe, at: Date.now() }));
  } catch {
    // Storage may be unavailable; the flow then falls back to the default destination.
  }
}

/** The remembered return path when it is still fresh (does not remove it; see the clear helper). */
export function peekRememberedAuthReturnPath(): string | null {
  try {
    const raw = window.localStorage.getItem(REMEMBERED_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    const { path, at } = parsed as { path?: unknown; at?: unknown };
    const age = typeof at === 'number' ? Date.now() - at : Number.NaN;
    if (!(age >= 0 && age <= REMEMBERED_TTL_MS)) return null;
    return safeReturnPath(path);
  } catch {
    return null;
  }
}

export function clearRememberedAuthReturnPath(): void {
  try {
    window.localStorage.removeItem(REMEMBERED_KEY);
  } catch {
    // Storage may be unavailable.
  }
}

/**
 * Drop a one-time `name` query parameter (default `token`) from the address bar after the page
 * has read it, so it does not stay in history, screenshots or the `Referer` of later requests.
 * Uses `history.replaceState` directly and keeps the router's history state.
 */
export function removeQueryParamFromAddressBar(name = 'token'): void {
  try {
    const url = new URL(window.location.href);
    if (!url.searchParams.has(name)) return;
    url.searchParams.delete(name);
    window.history.replaceState(window.history.state, '', `${url.pathname}${url.search}${url.hash}`);
  } catch {
    // Some embedded browsers refuse replaceState; the token then stays in the address bar.
  }
}
