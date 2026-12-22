/** Where sign-in goes when no safe return path was given. */
export const DEFAULT_AFTER_LOGIN_PATH = '/events';

export const ACCOUNT_PATHS = {
  profile: '/me/profile',
  notifications: '/me/profile/notifications',
  security: '/me/profile/security',
  appearance: '/me/profile/appearance',
} as const;

export const LEGACY_ACCOUNT_PATH = '/settings/notifications';

const ACCOUNT_SECTIONS = {
  'profile-details': ACCOUNT_PATHS.profile,
  'profile-photo': ACCOUNT_PATHS.profile,
  'profile-name': ACCOUNT_PATHS.profile,
  'applicant-profile': ACCOUNT_PATHS.profile,
  'profile-linkedin': ACCOUNT_PATHS.profile,
  'speaker-profile': ACCOUNT_PATHS.profile,
  'speaker-linkedin-url': ACCOUNT_PATHS.profile,
  'email-settings': ACCOUNT_PATHS.notifications,
  'email-change': ACCOUNT_PATHS.notifications,
  'email-ownership': ACCOUNT_PATHS.notifications,
  notifications: ACCOUNT_PATHS.notifications,
  security: ACCOUNT_PATHS.security,
  appearance: ACCOUNT_PATHS.appearance,
  'security-methods': ACCOUNT_PATHS.security,
  'mfa-security': ACCOUNT_PATHS.security,
  'deactivate-account': ACCOUNT_PATHS.security,
  'profile-details-title': ACCOUNT_PATHS.profile,
  'avatar-file-hint': ACCOUNT_PATHS.profile,
  'avatar-file-input': ACCOUNT_PATHS.profile,
  'avatar-editor-error': ACCOUNT_PATHS.profile,
  'profile-occupation': ACCOUNT_PATHS.profile,
  'profile-school': ACCOUNT_PATHS.profile,
  'profile-job-title': ACCOUNT_PATHS.profile,
  'profile-company': ACCOUNT_PATHS.profile,
  'profile-experience': ACCOUNT_PATHS.profile,
  'profile-facebook': ACCOUNT_PATHS.profile,
  'speaker-profile-heading': ACCOUNT_PATHS.profile,
  'speaker-headline': ACCOUNT_PATHS.profile,
  'speaker-default-bio': ACCOUNT_PATHS.profile,
  'speaker-github-url': ACCOUNT_PATHS.profile,
  'speaker-website-url': ACCOUNT_PATHS.profile,
  'email-settings-title': ACCOUNT_PATHS.notifications,
  'notifications-title': ACCOUNT_PATHS.notifications,
  'email-change-new-email': ACCOUNT_PATHS.notifications,
  'email-change-current-password': ACCOUNT_PATHS.notifications,
  'ownership-current-password': ACCOUNT_PATHS.notifications,
  'scoped-sub-tag-input': ACCOUNT_PATHS.notifications,
  'security-title': ACCOUNT_PATHS.security,
  'active-sessions': ACCOUNT_PATHS.security,
  'set-initial-password': ACCOUNT_PATHS.security,
  'set-initial-password-confirm': ACCOUNT_PATHS.security,
  'change-password': ACCOUNT_PATHS.security,
  'current-password': ACCOUNT_PATHS.security,
  'new-password': ACCOUNT_PATHS.security,
  'confirm-new-password': ACCOUNT_PATHS.security,
  'mfa-setup-password': ACCOUNT_PATHS.security,
  'enable-totp-code': ACCOUNT_PATHS.security,
  'disable-totp-password': ACCOUNT_PATHS.security,
  'disable-totp-code': ACCOUNT_PATHS.security,
  'disable-recovery-code': ACCOUNT_PATHS.security,
  'passkey-nickname-input': ACCOUNT_PATHS.security,
  'data-export-password': ACCOUNT_PATHS.security,
  'deactivate-current-password': ACCOUNT_PATHS.security,
  'deactivate-reason': ACCOUNT_PATHS.security,
  'step-up-password-form': ACCOUNT_PATHS.security,
  'step-up-current-password': ACCOUNT_PATHS.security,
} as const;

function accountSectionPath(section: string): string | undefined {
  if (Object.hasOwn(ACCOUNT_SECTIONS, section)) {
    return ACCOUNT_SECTIONS[section as keyof typeof ACCOUNT_SECTIONS];
  }
  return undefined;
}

export function isAccountPath(pathname: string): boolean {
  const path = pathname.toLowerCase().replace(/\/+$/, '');
  return path === LEGACY_ACCOUNT_PATH || Object.values(ACCOUNT_PATHS).some((entry) => entry === path);
}

const STEP_UP_SECTIONS: Readonly<Record<string, string>> = {
  email_change_request: 'email-change',
  email_ownership_request: 'email-ownership',
  oauth_link: 'security-methods',
  oauth_unlink: 'security-methods',
  password_set: 'security-methods',
  password_change: 'security-methods',
  password_remove: 'security-methods',
  totp_setup: 'mfa-security',
  totp_disable: 'mfa-security',
  account_deactivate: 'deactivate-account',
  passkey_register: 'passkey-nickname-input',
  passkey_delete: 'passkey-nickname-input',
  data_export: 'data-export-password',
};

export function resolveAccountLocation(pathname: string, search: string, hash: string) {
  const path = pathname.toLowerCase().replace(/\/+$/, '');
  const params = new URLSearchParams(search);
  const encodedSection = params.get('account_section');
  let section = hash.slice(1) || encodedSection || '';
  if (section === 'speaker-linkedin-url') section = 'profile-linkedin';
  if (params.get('incomplete') === '1' && (!section || section === 'profile-details')) {
    section = 'applicant-profile';
  }
  const legacy = path === LEGACY_ACCOUNT_PATH;
  if (!section && legacy && (params.get('step_up') === 'ready' || params.has('oauth_error'))) {
    const action = params.get('action') ?? '';
    if (Object.hasOwn(STEP_UP_SECTIONS, action)) section = STEP_UP_SECTIONS[action];
  }
  if (section === 'profile-details-title') section = 'profile-details';
  if (section === 'security-title') section = 'security';
  const oauthReturn = ['oauth_status', 'oauth_error', 'step_up'].some((key) => params.has(key));
  const targetPath = accountSectionPath(section)
    ?? (legacy ? (oauthReturn ? ACCOUNT_PATHS.security : ACCOUNT_PATHS.notifications) : path);

  if (encodedSection !== null) params.delete('account_section');
  return {
    pathname: targetPath,
    search: encodedSection === null ? search : params.toString() ? '?' + params.toString() : '',
    hash: accountSectionPath(section) ? '#' + section : hash,
  };
}

export function accountAuthReturnPath(pathname: string, search: string, hash: string): string {
  const section = hash.slice(1);
  if (!isAccountPath(pathname) || !accountSectionPath(section)) return pathname + search;
  const params = new URLSearchParams(search);
  params.set('account_section', section);
  return pathname + '?' + params.toString();
}

/** Pages of the sign-in flow: a guest there keeps the `next` it already carries. */
const AUTH_FLOW_PATHS = new Set([
  '/login',
  '/register',
  '/verify-email',
  '/forgot-password',
  '/reset-password',
  '/unsubscribe',
  '/rsvp/reconfirm',
  '/account-suspended',
  // Multi-account pages (ADR-multi-account 3.9.5): they carry `next` and are never return targets.
  '/accounts/add',
  '/accounts/choose',
  '/accounts',
]);

/** Pages that are never a return target: the sign-in flow and every page that consumes a token. */
const NON_RETURN_PATHS = new Set([...AUTH_FLOW_PATHS, '/me/email-change', '/me/email-ownership']);

/** `pathname` belongs to the sign-in flow or consumes a token (never kept across an account change). */
export function isNonReturnPath(pathname: string): boolean {
  return NON_RETURN_PATHS.has(pathname.replace(/\/+$/, '').toLowerCase());
}

// Keep these routes in sync with validate_safe_redirect_path in src/settings/oauth.rs.
const ALLOWED_RETURN_EXACT = new Set([
  '/',
  '/events',
  '/calendar',
  '/resources',
  '/topics',
  '/speaker-apply',
  '/my/events',
  '/my/registrations',
  '/my/submissions',
  '/my/engagement',
  '/me',
  '/notifications',
  LEGACY_ACCOUNT_PATH,
  '/privacy',
  '/terms',
  '/admin',
  '/series',
  '/topic-bank',
]);
const ALLOWED_RETURN_PREFIXES = ['/events/', '/me/', '/admin/', '/my/'];
const RETURN_DETAIL_ROOTS = new Set(['series', 'topic-bank', 'speakers', 'certificates']);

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
 * - at most 256 UTF-8 bytes (before and after cleaning), no `#`, `@` or `://`;
 * - the path must be on the allow-list (main's rule) and not a sign-in or token page;
 * - query keys `token`, `code`, `state`, `mfa_challenge_token` and `oauth_error` are removed.
 * Returns `null` when the path is refused. Every link and stored value built from a return path
 * goes through this, and so does the Google OAuth `redirect_after`.
 */
export function safeReturnPath(raw: unknown): string | null {
  const byteLength = (value: string) => new TextEncoder().encode(value).length;
  if (typeof raw !== 'string' || byteLength(raw) > MAX_RETURN_PATH_LENGTH) return null;
  if (raw.includes('#') || raw.includes('@') || raw.includes('://')) return null;
  const internal = safeInternalPath(raw);
  if (!internal) return null;
  const [path] = internal.split('?', 1);
  if (path.endsWith(' ')) return null;
  const segments = path.slice(1).split('/');
  // Check the original segments before URL can normalize dot segments.
  const decoded: string[] = [];
  try {
    for (const [index, segment] of segments.entries()) {
      if (!segment && index !== segments.length - 1) return null;
      const value = decodeURIComponent(segment);
      if (value === '.' || value === '..' || /[/%\\?#@]/u.test(value) ||
          [...value].some((character) => character.charCodeAt(0) <= 0x1f || character.charCodeAt(0) === 0x7f)) return null;
      decoded.push(value);
    }
  } catch {
    return null;
  }
  if (NON_RETURN_PATHS.has(('/' + decoded.join('/')).replace(/\/$/, '').toLowerCase())) return null;

  const detail = RETURN_DETAIL_ROOTS.has(segments[0]) && segments.length === 2 && segments[1] !== '';
  if (!detail && !ALLOWED_RETURN_EXACT.has(path) && !ALLOWED_RETURN_PREFIXES.some((prefix) => path.startsWith(prefix))) {
    return null;
  }
  const url = new URL(internal, 'https://same-origin.invalid');
  for (const key of [...url.searchParams.keys()]) {
    if (SECRET_QUERY_KEYS.has(key.toLowerCase())) url.searchParams.delete(key);
  }
  const cleaned = safeInternalPath(`${url.pathname}${url.search}`);
  return cleaned && byteLength(cleaned) <= MAX_RETURN_PATH_LENGTH ? cleaned : null;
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
