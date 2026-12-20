import type { MultiAccountBootstrapView, UserView } from '../types/api';
import { ApiError } from './apiError';
import {
  DEFAULT_SAFE_RETRY_CONFIG,
  TransportFailureError,
  fetchWithBoundedRetry,
  isAbortError,
  parseRetryAfterSeconds,
  type SafeRetryOptions,
} from './httpRetry';
import { noteServerDate } from './offlineClock';

export interface BootstrapAuthResult {
  authenticated: boolean;
  user: UserView | null;
  csrf_token: string;
  attempt_matched?: boolean;
  google_oauth_enabled?: boolean;
  mfa_pending?: boolean;
  kiosk_locked_event_id?: string | null;
  /** Multi-account state of this browser; absent from an older API (means disabled). */
  multi_account?: MultiAccountBootstrapView;
  /** Seconds until the session's `expires_at` (authenticated answers only). */
  session_expires_in?: number;
  fromLegacyFallback?: boolean;
}

interface CsrfFlightEntry {
  epoch: number;
  promise: Promise<string>;
}

interface BootstrapFlightEntry {
  epoch: number;
  promise: Promise<BootstrapAuthResult>;
}

let cachedCsrfToken: string | null = null;
let csrfEpoch = 0;
let inFlightCsrf: CsrfFlightEntry | null = null;
let inFlightBootstrap: BootstrapFlightEntry | null = null;

export function getCachedCsrfToken(): string | null {
  return cachedCsrfToken;
}

export function getCsrfEpoch(): number {
  return csrfEpoch;
}

/**
 * Advance the auth/CSRF epoch and drop cached tokens + in-flight startup promises so responses from
 * pre-login/pre-logout requests can never overwrite newer auth state.
 */
export function invalidateCsrfEpoch(): number {
  csrfEpoch += 1;
  cachedCsrfToken = null;
  inFlightCsrf = null;
  inFlightBootstrap = null;
  return csrfEpoch;
}

export function clearCsrfToken(): void {
  invalidateCsrfEpoch();
}

/**
 * Store a session-bound CSRF token minted by a completed login/MFA/passkey/renew response and bump
 * the epoch so older in-flight guest/bootstrap requests cannot replace it with `p.*`.
 */
export function advanceSessionCsrfEpoch(token: string | null): number {
  csrfEpoch += 1;
  inFlightCsrf = null;
  inFlightBootstrap = null;
  cachedCsrfToken = token;
  return csrfEpoch;
}

export function setCsrfToken(token: string | null, expectedEpoch?: number): boolean {
  if (expectedEpoch !== undefined && expectedEpoch !== csrfEpoch) {
    return false;
  }
  if (token === null) {
    clearCsrfToken();
    return true;
  }
  // Never allow a guest pre-auth token to downgrade a live session token (`a.*`).
  if (cachedCsrfToken?.startsWith('a.') && token.startsWith('p.')) {
    return false;
  }
  cachedCsrfToken = token;
  return true;
}

function awaitWithCallerAbort<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) {
    return promise;
  }
  if (signal.aborted) {
    return Promise.reject(new DOMException('The operation was aborted.', 'AbortError'));
  }
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    const onAbort = () => {
      if (settled) return;
      settled = true;
      reject(new DOMException('The operation was aborted.', 'AbortError'));
    };
    signal.addEventListener('abort', onAbort, { once: true });
    promise.then(
      (val) => {
        if (settled) return;
        settled = true;
        signal.removeEventListener('abort', onAbort);
        resolve(val);
      },
      (err) => {
        if (settled) return;
        settled = true;
        signal.removeEventListener('abort', onAbort);
        reject(err);
      },
    );
  });
}

function parseErrorJson(text: string): {
  error?: string;
  description?: string;
  errors?: Record<string, unknown>;
} | null {
  try {
    const parsed = JSON.parse(text) as unknown;
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

async function responseToApiError(response: Response): Promise<ApiError> {
  let body: {
    error?: string;
    description?: string;
    errors?: Record<string, unknown>;
  } | null = null;
  try {
    const text = await response.text();
    if (text) body = parseErrorJson(text);
  } catch {
    body = null;
  }
  const headerRetry = parseRetryAfterSeconds(response.headers.get('retry-after'));
  const bodyRetry =
    body?.errors && typeof body.errors.retry_after_seconds === 'number'
      ? Math.max(1, Math.ceil(body.errors.retry_after_seconds))
      : null;

  return new ApiError({
    status: response.status,
    code: body?.error || `http_${response.status}`,
    description:
      body?.description ||
      (response.status === 429
        ? 'Too many requests. Wait a moment and try again.'
        : `Request failed (${response.status})`),
    errors: body?.errors,
    requestId: response.headers.get('x-request-id'),
    retryAfterSeconds: headerRetry ?? bodyRetry,
  });
}

function transportFailureToApiError(err: TransportFailureError): Promise<ApiError> {
  if (err.response) {
    return responseToApiError(err.response);
  }
  return Promise.resolve(
    new ApiError({
      status: err.status,
      code: err.code,
      description: err.message,
      retryAfterSeconds: err.retryAfterSeconds,
    }),
  );
}

async function fetchCsrfInternal(requestEpoch: number): Promise<string> {
  try {
    const { response } = await fetchWithBoundedRetry(
      '/api/v1/auth/csrf',
      {
        method: 'GET',
        credentials: 'include',
        headers: { Accept: 'application/json' },
        cache: 'no-store',
      },
      {
        ...DEFAULT_SAFE_RETRY_CONFIG,
      },
    );

    if (!response.ok) {
      throw await responseToApiError(response);
    }

    const data = (await response.json()) as { csrf_token?: unknown };
    if (typeof data?.csrf_token !== 'string' || !data.csrf_token) {
      throw new ApiError({
        status: response.status,
        code: 'invalid_response',
        description: 'CSRF endpoint returned an invalid response.',
      });
    }

    setCsrfToken(data.csrf_token, requestEpoch);
    return data.csrf_token;
  } catch (err) {
    if (err instanceof TransportFailureError) {
      throw await transportFailureToApiError(err);
    }
    throw err;
  }
}

async function legacyBootstrapFallback(
  requestEpoch: number,
  retryOptions?: SafeRetryOptions,
): Promise<BootstrapAuthResult> {
  const retryCfg = { ...DEFAULT_SAFE_RETRY_CONFIG, ...retryOptions };
  let meResp: Response;
  try {
    ({ response: meResp } = await fetchWithBoundedRetry(
      '/api/v1/me',
      {
        method: 'GET',
        credentials: 'include',
        headers: { Accept: 'application/json' },
        cache: 'no-store',
      },
      retryCfg,
    ));
  } catch (err) {
    if (err instanceof TransportFailureError) {
      throw await transportFailureToApiError(err);
    }
    throw err;
  }

  let authenticated = false;
  let user: UserView | null = null;

  if (meResp.ok) {
    authenticated = true;
    user = (await meResp.json()) as UserView;
  } else if (meResp.status !== 401) {
    throw await responseToApiError(meResp);
  }

  // Try warming CSRF token on rolling-deploy fallback without crashing read-only tests if absent.
  let csrfToken = cachedCsrfToken ?? '';
  try {
    const { response: csrfResp } = await fetchWithBoundedRetry(
      '/api/v1/auth/csrf',
      {
        method: 'GET',
        credentials: 'include',
        headers: { Accept: 'application/json' },
        cache: 'no-store',
      },
      { ...retryCfg, maxAttempts: 2 },
    );
    if (csrfResp.ok) {
      const payload = (await csrfResp.json()) as { csrf_token?: unknown };
      if (typeof payload?.csrf_token === 'string' && payload.csrf_token) {
        csrfToken = payload.csrf_token;
        setCsrfToken(csrfToken, requestEpoch);
      }
    } else if (csrfResp.status !== 404 && csrfResp.status !== 405) {
      throw await responseToApiError(csrfResp);
    }
  } catch (err) {
    if (err instanceof ApiError) throw err;
    if (err instanceof TransportFailureError) {
      throw await transportFailureToApiError(err);
    }
    if (!isAbortError(err)) {
      throw err;
    }
  }

  return {
    authenticated,
    user,
    csrf_token: csrfToken,
    fromLegacyFallback: true,
  };
}

function parseMultiAccount(raw: unknown): MultiAccountBootstrapView | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const block = raw as Record<string, unknown>;
  if (typeof block.enabled !== 'boolean') return undefined;
  const parsed: MultiAccountBootstrapView = { enabled: block.enabled };
  if (
    typeof block.account_count === 'number' &&
    Number.isInteger(block.account_count) &&
    block.account_count >= 0
  ) {
    parsed.account_count = block.account_count;
  }
  if (typeof block.out_of_sync === 'boolean') {
    parsed.out_of_sync = block.out_of_sync;
  }
  return parsed;
}

async function fetchBootstrapInternal(
  requestEpoch: number,
  options?: {
    attemptId?: string;
    retryOptions?: SafeRetryOptions;
  },
): Promise<BootstrapAuthResult> {
  const headers: Record<string, string> = {
    Accept: 'application/json',
  };
  if (options?.attemptId) {
    headers['X-Login-Attempt-Id'] = options.attemptId;
  }

  const retryCfg = { ...DEFAULT_SAFE_RETRY_CONFIG, ...options?.retryOptions };

  try {
    const { response } = await fetchWithBoundedRetry(
      '/api/v1/auth/bootstrap',
      {
        method: 'GET',
        credentials: 'include',
        headers,
        cache: 'no-store',
      },
      retryCfg,
    );

    if (response.status === 404 || response.status === 405) {
      return await legacyBootstrapFallback(requestEpoch, options?.retryOptions);
    }

    if (!response.ok) {
      throw await responseToApiError(response);
    }

    // The first answer of each page also gives the offline check-in clock the server time (A3).
    noteServerDate(response.headers.get('date'));
    const data = (await response.json()) as Partial<BootstrapAuthResult>;
    if (typeof data?.authenticated !== 'boolean' || typeof data?.csrf_token !== 'string') {
      throw new ApiError({
        status: response.status,
        code: 'invalid_response',
        description: 'Bootstrap endpoint returned an unexpected payload.',
      });
    }

    setCsrfToken(data.csrf_token, requestEpoch);

    const multiAccount = parseMultiAccount(data.multi_account);
    const sessionExpiresIn =
      data.authenticated &&
      typeof data.session_expires_in === 'number' &&
      Number.isFinite(data.session_expires_in) &&
      data.session_expires_in >= 0
        ? data.session_expires_in
        : undefined;

    return {
      authenticated: data.authenticated,
      user: data.authenticated ? (data.user ?? null) : null,
      csrf_token: data.csrf_token,
      attempt_matched:
        typeof data.attempt_matched === 'boolean' ? data.attempt_matched : undefined,
      google_oauth_enabled:
        typeof data.google_oauth_enabled === 'boolean' ? data.google_oauth_enabled : undefined,
      mfa_pending: typeof data.mfa_pending === 'boolean' ? data.mfa_pending : undefined,
      kiosk_locked_event_id:
        typeof data.kiosk_locked_event_id === 'string' && data.kiosk_locked_event_id.length > 0
          ? data.kiosk_locked_event_id
          : null,
      ...(multiAccount ? { multi_account: multiAccount } : {}),
      ...(sessionExpiresIn !== undefined ? { session_expires_in: sessionExpiresIn } : {}),
    };
  } catch (err) {
    if (err instanceof TransportFailureError) {
      throw await transportFailureToApiError(err);
    }
    throw err;
  }
}

/**
 * Single-flight authentication bootstrap (`GET /api/v1/auth/bootstrap`).
 * Deduplicates concurrent initialization calls, survives React StrictMode unmount without cancelling
 * shared work needed by other callers, and prevents stale responses from clobbering newer epochs.
 *
 * Identity discovery: this request, `/api/v1/auth/csrf` and the legacy fallback (`/api/v1/me`)
 * send no `X-Account-Context` and never wait for the tab's identity (ADR-multi-account 3.9.2).
 */
export async function bootstrapAuth(options?: {
  forceRefresh?: boolean;
  attemptId?: string;
  signal?: AbortSignal;
  retryOptions?: SafeRetryOptions;
}): Promise<BootstrapAuthResult> {
  if (options?.signal?.aborted) {
    throw new DOMException('The operation was aborted.', 'AbortError');
  }

  // Recovery reconciliation requests include a per-attempt correlation header and must not piggyback
  // on an anonymous initialization flight.
  if (options?.attemptId) {
    const requestEpoch = csrfEpoch;
    return awaitWithCallerAbort(
      fetchBootstrapInternal(requestEpoch, {
        attemptId: options.attemptId,
        retryOptions: options.retryOptions,
      }),
      options?.signal,
    );
  }

  if (!options?.forceRefresh && inFlightBootstrap && inFlightBootstrap.epoch === csrfEpoch) {
    return awaitWithCallerAbort(inFlightBootstrap.promise, options?.signal);
  }

  const requestEpoch = csrfEpoch;
  const sharedPromise = fetchBootstrapInternal(requestEpoch, {
    retryOptions: options?.retryOptions,
  }).finally(() => {
    if (inFlightBootstrap?.promise === sharedPromise) {
      inFlightBootstrap = null;
    }
  });

  inFlightBootstrap = {
    epoch: requestEpoch,
    promise: sharedPromise,
  };

  return awaitWithCallerAbort(sharedPromise, options?.signal);
}

/**
 * Ensure an in-memory CSRF token is initialized, deduplicating concurrent requests and joining any
 * live `bootstrapAuth()` flight when `forceRefresh` is false.
 */
export async function ensureCsrfToken(
  forceRefresh = false,
  options?: { signal?: AbortSignal },
): Promise<string> {
  if (options?.signal?.aborted) {
    throw new DOMException('The operation was aborted.', 'AbortError');
  }

  if (!forceRefresh && cachedCsrfToken) {
    return cachedCsrfToken;
  }

  if (!forceRefresh && inFlightBootstrap && inFlightBootstrap.epoch === csrfEpoch) {
    const boot = await awaitWithCallerAbort(inFlightBootstrap.promise, options?.signal);
    if (boot.csrf_token) {
      return boot.csrf_token;
    }
  }

  if (!forceRefresh && inFlightCsrf && inFlightCsrf.epoch === csrfEpoch) {
    return awaitWithCallerAbort(inFlightCsrf.promise, options?.signal);
  }

  const requestEpoch = csrfEpoch;
  const sharedPromise = fetchCsrfInternal(requestEpoch).finally(() => {
    if (inFlightCsrf?.promise === sharedPromise) {
      inFlightCsrf = null;
    }
  });

  inFlightCsrf = {
    epoch: requestEpoch,
    promise: sharedPromise,
  };

  return awaitWithCallerAbort(sharedPromise, options?.signal);
}
