/**
 * Reusable bounded exponential-backoff retry + Retry-After + AbortController transport helper
 * for safe authentication/session reads (`GET /api/v1/auth/bootstrap`, `/csrf`, `/me`).
 */

export const DEFAULT_SAFE_RETRY_CONFIG = {
  maxAttempts: 3,
  initialBackoffMs: 500,
  backoffMultiplier: 2,
  jitterMaxMs: 300,
  attemptTimeoutMs: 12_000,
  overallDeadlineMs: 25_000,
} as const;

export interface SafeRetryOptions {
  maxAttempts?: number;
  initialBackoffMs?: number;
  backoffMultiplier?: number;
  jitterMaxMs?: number;
  attemptTimeoutMs?: number;
  overallDeadlineMs?: number;
  signal?: AbortSignal;
  /** Default: retries 408, 429, 502, 503, 504. */
  isRetryableStatus?: (status: number) => boolean;
  onRetry?: (info: { attempt: number; delayMs: number; reason: string }) => void;
}

export class TransportFailureError extends Error {
  readonly kind: 'network' | 'timeout' | 'rate_limited';
  readonly status: number;
  readonly retryAfterSeconds: number | null;
  readonly code: string;
  readonly response?: Response;

  constructor(opts: {
    kind: 'network' | 'timeout' | 'rate_limited';
    status: number;
    code: string;
    message: string;
    retryAfterSeconds?: number | null;
    response?: Response;
  }) {
    super(opts.message);
    this.name = 'TransportFailureError';
    this.kind = opts.kind;
    this.status = opts.status;
    this.code = opts.code;
    this.retryAfterSeconds = opts.retryAfterSeconds ?? null;
    this.response = opts.response;
  }
}

export function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

/**
 * Parse RFC 9110 `Retry-After` supporting both non-negative delta-seconds and HTTP-dates.
 * Returns delay in milliseconds, or `null` when absent/invalid.
 */
export function parseRetryAfterMs(headerValue: string | null): number | null {
  if (!headerValue) return null;
  const trimmed = headerValue.trim();
  if (!trimmed) return null;

  if (/^\d+$/.test(trimmed)) {
    const secs = Number(trimmed);
    if (Number.isFinite(secs) && secs >= 0) {
      return secs * 1000;
    }
    return null;
  }

  const targetEpochMs = Date.parse(trimmed);
  if (Number.isFinite(targetEpochMs)) {
    return Math.max(0, targetEpochMs - Date.now());
  }
  return null;
}

export function parseRetryAfterSeconds(headerValue: string | null): number | null {
  const ms = parseRetryAfterMs(headerValue);
  if (ms === null) return null;
  return Math.max(1, Math.ceil(ms / 1000));
}

export function isTransientHttpStatus(status: number): boolean {
  return status === 408 || status === 429 || status === 502 || status === 503 || status === 504;
}

export function computeBackoffDelayMs(
  attemptIndex: number,
  initialBackoffMs: number,
  backoffMultiplier: number,
  jitterMaxMs: number,
): number {
  const exp = Math.max(0, attemptIndex - 1);
  const base = initialBackoffMs * Math.pow(backoffMultiplier, exp);
  const jitter = jitterMaxMs > 0 ? Math.floor(Math.random() * (jitterMaxMs + 1)) : 0;
  return Math.round(base + jitter);
}

export function sleepWithAbort(ms: number, signal?: AbortSignal): Promise<void> {
  if (signal?.aborted) {
    return Promise.reject(new DOMException('The operation was aborted.', 'AbortError'));
  }
  if (ms <= 0) return Promise.resolve();

  return new Promise((resolve, reject) => {
    let settled = false;
    const onAbort = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new DOMException('The operation was aborted.', 'AbortError'));
    };
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

/**
 * Execute an idempotent safe `fetch` call with bounded retries, per-attempt timeout,
 * overall operation deadline precedence, exponential backoff + jitter, `Retry-After` respect,
 * and clean `AbortController` handling.
 */
export async function fetchWithBoundedRetry(
  url: string,
  init: RequestInit,
  options?: SafeRetryOptions,
): Promise<{ response: Response; attemptsUsed: number }> {
  const maxAttempts = Math.max(1, options?.maxAttempts ?? DEFAULT_SAFE_RETRY_CONFIG.maxAttempts);
  const initialBackoffMs =
    options?.initialBackoffMs ?? DEFAULT_SAFE_RETRY_CONFIG.initialBackoffMs;
  const backoffMultiplier =
    options?.backoffMultiplier ?? DEFAULT_SAFE_RETRY_CONFIG.backoffMultiplier;
  const jitterMaxMs = options?.jitterMaxMs ?? DEFAULT_SAFE_RETRY_CONFIG.jitterMaxMs;
  const attemptTimeoutMs =
    options?.attemptTimeoutMs ?? DEFAULT_SAFE_RETRY_CONFIG.attemptTimeoutMs;
  const overallDeadlineMs =
    options?.overallDeadlineMs ?? DEFAULT_SAFE_RETRY_CONFIG.overallDeadlineMs;
  const isRetryable = options?.isRetryableStatus ?? isTransientHttpStatus;

  if (options?.signal?.aborted) {
    throw new DOMException('The operation was aborted.', 'AbortError');
  }

  const deadlineAt = Date.now() + overallDeadlineMs;
  let lastError: TransportFailureError | null = null;

  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    if (options?.signal?.aborted) {
      throw new DOMException('The operation was aborted.', 'AbortError');
    }

    const remainingBeforeAttempt = deadlineAt - Date.now();
    if (remainingBeforeAttempt <= 0) {
      throw (
        lastError ??
        new TransportFailureError({
          kind: 'timeout',
          status: 408,
          code: 'request_timeout',
          message: 'Authentication check timed out while waiting for the server.',
        })
      );
    }

    const perAttemptBudget = Math.max(1, Math.min(attemptTimeoutMs, remainingBeforeAttempt));
    const attemptController = new AbortController();
    let timedOut = false;

    const onCallerAbort = () => {
      attemptController.abort();
    };
    options?.signal?.addEventListener('abort', onCallerAbort, { once: true });

    const timeoutTimer = setTimeout(() => {
      timedOut = true;
      attemptController.abort();
    }, perAttemptBudget);

    let fetchHeaders = init.headers;
    if (attempt >= 2) {
      const mergedHeaders = new Headers(init.headers);
      mergedHeaders.set('X-Auth-Attempt', String(attempt));
      fetchHeaders = mergedHeaders;
    }

    try {
      const response = await fetch(url, {
        ...init,
        headers: fetchHeaders,
        signal: attemptController.signal,
      });

      clearTimeout(timeoutTimer);
      options?.signal?.removeEventListener('abort', onCallerAbort);

      if (!isRetryable(response.status)) {
        return { response, attemptsUsed: attempt };
      }

      const retryAfterMs = parseRetryAfterMs(response.headers.get('retry-after'));
      const retryAfterSeconds = parseRetryAfterSeconds(response.headers.get('retry-after'));

      if (response.status === 429) {
        if (attempt >= maxAttempts) {
          throw new TransportFailureError({
            kind: 'rate_limited',
            status: 429,
            code: 'rate_limited',
            message: 'Too many requests. Please wait before trying again.',
            retryAfterSeconds,
            response,
          });
        }
        // Respect server Retry-After strictly: never retry earlier than instructed.
        const minWaitMs =
          retryAfterMs !== null
            ? retryAfterMs + Math.floor(Math.random() * 150)
            : computeBackoffDelayMs(attempt, initialBackoffMs, backoffMultiplier, jitterMaxMs);
        if (Date.now() + minWaitMs >= deadlineAt) {
          throw new TransportFailureError({
            kind: 'rate_limited',
            status: 429,
            code: 'rate_limited',
            message: 'Too many requests. Please wait before trying again.',
            retryAfterSeconds,
            response,
          });
        }
        options?.onRetry?.({
          attempt,
          delayMs: minWaitMs,
          reason: 'http_429',
        });
        await sleepWithAbort(minWaitMs, options?.signal);
        continue;
      }

      // Transient HTTP error (408, 502, 503, 504)
      lastError = new TransportFailureError({
        kind: response.status === 408 ? 'timeout' : 'network',
        status: response.status,
        code: response.status === 408 ? 'request_timeout' : `http_${response.status}`,
        message:
          response.status === 408
            ? 'The server took too long to respond.'
            : 'Service temporarily unavailable.',
        retryAfterSeconds,
        response,
      });

      if (attempt >= maxAttempts) {
        return { response, attemptsUsed: attempt };
      }

      const delayMs = computeBackoffDelayMs(
        attempt,
        initialBackoffMs,
        backoffMultiplier,
        jitterMaxMs,
      );
      if (Date.now() + delayMs >= deadlineAt) {
        return { response, attemptsUsed: attempt };
      }

      options?.onRetry?.({
        attempt,
        delayMs,
        reason: `http_${response.status}`,
      });
      await sleepWithAbort(delayMs, options?.signal);
    } catch (err) {
      clearTimeout(timeoutTimer);
      options?.signal?.removeEventListener('abort', onCallerAbort);

      if (options?.signal?.aborted) {
        throw new DOMException('The operation was aborted.', 'AbortError');
      }

      if (err instanceof TransportFailureError) {
        throw err;
      }

      const isTimeoutFailure = timedOut || isAbortError(err);
      lastError = new TransportFailureError({
        kind: isTimeoutFailure ? 'timeout' : 'network',
        status: isTimeoutFailure ? 408 : 0,
        code: isTimeoutFailure ? 'request_timeout' : 'network_error',
        message: isTimeoutFailure
          ? 'The connection timed out while contacting the server.'
          : 'Network error — could not connect to the server.',
      });

      if (attempt >= maxAttempts) {
        throw lastError;
      }

      const delayMs = computeBackoffDelayMs(
        attempt,
        initialBackoffMs,
        backoffMultiplier,
        jitterMaxMs,
      );
      if (Date.now() + delayMs >= deadlineAt) {
        throw lastError;
      }

      options?.onRetry?.({
        attempt,
        delayMs,
        reason: isTimeoutFailure ? 'timeout' : 'network',
      });
      await sleepWithAbort(delayMs, options?.signal);
    }
  }

  throw (
    lastError ??
    new TransportFailureError({
      kind: 'network',
      status: 0,
      code: 'network_error',
      message: 'Network error — could not connect to the server.',
    })
  );
}
