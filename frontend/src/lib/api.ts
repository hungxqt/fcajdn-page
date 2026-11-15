import { clearSession, getAccessToken } from './storage';
import type { ErrorDetailBody } from '../types/api';

export class ApiError extends Error {
  status: number;
  code: string;
  description: string;
  errors?: Record<string, unknown>;
  requestId?: string | null;
  retryAfterSeconds?: number | null;

  constructor(params: {
    status: number;
    code: string;
    description: string;
    errors?: Record<string, unknown>;
    requestId?: string | null;
    retryAfterSeconds?: number | null;
  }) {
    super(params.description || params.code);
    this.name = 'ApiError';
    this.status = params.status;
    this.code = params.code;
    this.description = params.description;
    this.errors = params.errors;
    this.requestId = params.requestId;
    this.retryAfterSeconds = params.retryAfterSeconds;
  }
}

type UnauthorizedHandler = () => void;
let unauthorizedHandler: UnauthorizedHandler | null = null;

export function setUnauthorizedHandler(handler: UnauthorizedHandler | null): void {
  unauthorizedHandler = handler;
}

export interface ApiRequestOptions {
  method?: 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE';
  body?: unknown;
  query?: Record<string, string | number | boolean | undefined | null>;
  signal?: AbortSignal;
  /** Skip triggering the global 401 handler (e.g. during login/refresh probes). */
  skipAuthRedirect?: boolean;
  /** Enable Retry-After backoff on 408 / 429 / 503 (defaults true for GET or idempotent POSTs when set). */
  retryOnTransient?: boolean;
  maxAttempts?: number;
}

const MAX_RETRY_DELAY_MS = 10_000;

function buildUrl(path: string, query?: ApiRequestOptions['query']): string {
  if (!path.startsWith('/api/')) {
    throw new Error(`Refusing non-API relative URL in apiFetch: ${path}`);
  }
  if (!query) {
    return path;
  }
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined && value !== null && value !== '') {
      params.set(key, String(value));
    }
  }
  const qs = params.toString();
  return qs ? `${path}?${qs}` : path;
}

function parseRetryAfterMs(header: string | null, attempt: number): number {
  if (header) {
    const secs = Number(header);
    if (Number.isFinite(secs) && secs >= 0) {
      return Math.min(secs * 1000, MAX_RETRY_DELAY_MS);
    }
    const targetMs = Date.parse(header);
    if (Number.isFinite(targetMs)) {
      return Math.min(Math.max(0, targetMs - Date.now()), MAX_RETRY_DELAY_MS);
    }
  }
  return Math.min(500 * 2 ** (attempt - 1), MAX_RETRY_DELAY_MS);
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new DOMException('Aborted', 'AbortError'));
      return;
    }
    const id = window.setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      window.clearTimeout(id);
      reject(new DOMException('Aborted', 'AbortError'));
    };
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

async function parseErrorBody(res: Response): Promise<ErrorDetailBody | null> {
  const text = await res.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as ErrorDetailBody;
  } catch {
    return { description: text };
  }
}

export async function apiFetch<T>(path: string, options: ApiRequestOptions = {}): Promise<T> {
  const method = options.method ?? 'GET';
  const url = buildUrl(path, options.query);
  const canRetry = options.retryOnTransient ?? method === 'GET';
  const maxAttempts = Math.max(1, options.maxAttempts ?? (canRetry ? 3 : 1));

  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    const headers: Record<string, string> = {
      Accept: 'application/json',
    };
    // Only attach bearer token to same-origin relative /api/* paths.
    const token = getAccessToken();
    if (token && url.startsWith('/api/')) {
      headers.Authorization = `Bearer ${token}`;
    }

    let bodyStr: string | undefined;
    if (options.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      bodyStr = JSON.stringify(options.body);
    }

    let res: Response;
    try {
      res = await fetch(url, {
        method,
        headers,
        body: bodyStr,
        signal: options.signal,
      });
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        throw err;
      }
      if (attempt < maxAttempts && canRetry) {
        await sleep(parseRetryAfterMs(null, attempt), options.signal);
        continue;
      }
      throw new ApiError({
        status: 0,
        code: 'network_error',
        description: 'Không thể kết nối đến máy chủ. Vui lòng kiểm tra mạng và thử lại.',
      });
    }

    if (res.ok) {
      if (res.status === 204) {
        return undefined as T;
      }
      const text = await res.text();
      if (!text) {
        return undefined as T;
      }
      return JSON.parse(text) as T;
    }

    const requestId = res.headers.get('x-request-id');
    const retryAfterHeader = res.headers.get('retry-after');
    const retryAfterSec = retryAfterHeader ? Number(retryAfterHeader) : null;

    if (
      canRetry &&
      attempt < maxAttempts &&
      (res.status === 408 || res.status === 429 || res.status === 503)
    ) {
      await sleep(parseRetryAfterMs(retryAfterHeader, attempt), options.signal);
      continue;
    }

    const body = await parseErrorBody(res);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || `Yêu cầu thất bại (${res.status})`;

    if (res.status === 401 && !options.skipAuthRedirect) {
      clearSession();
      unauthorizedHandler?.();
    }

    throw new ApiError({
      status: res.status,
      code,
      description,
      errors: body?.errors,
      requestId,
      retryAfterSeconds: Number.isFinite(retryAfterSec) ? retryAfterSec : null,
    });
  }

  throw new ApiError({
    status: 503,
    code: 'service_unavailable',
    description: 'Dịch vụ tạm thời không khả dụng.',
  });
}
