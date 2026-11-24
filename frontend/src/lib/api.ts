import { clearAvatarCache, isSafeSameOriginApiUrl } from './avatarCache';
import { clearCsrfToken, ensureCsrfToken, getCachedCsrfToken, setCsrfToken } from './csrf';
import { purgeLegacyAuthStorage } from './storage';
import type {
  AdminAnnouncementView,
  AdminAuditLogQueryParams,
  AdminAuditLogView,
  AdminEmailOwnershipSettingsPatchPayload,
  AdminEmailOwnershipSettingsView,
  AdminEmailView,
  AdminEventStaffListResponse,
  AdminEventStaffView,
  AdminEventView,
  AdminIntakeQuestionsResponse,
  AdminOpsHealthView,
  AdminSpeakerSubmissionView,
  AssignEventStaffPayload,
  AvatarUploadErrorPayload,
  AvatarUploadStatusView,
  BatchReviewRegistrationsPayload,
  BatchReviewRegistrationsView,
  CertificateOwnerView,
  CertificatePublicView,
  CheckInPackResponse,
  CloneEventPayload,
  CreateAnnouncementPayload,
  EmailChangeRequestResponse,
  EmailOwnershipConfirmResponse,
  EmailOwnershipPolicyView,
  EmailPreviewPayload,
  EmailPreviewView,
  EmailSuppressionListResponse,
  EmailSuppressionView,
  ErrorDetailBody,
  LiftEmailSuppressionPayload,
  ListEmailSuppressionsParams,
  ListMyNotificationsParams,
  ListMyStaffEventsParams,
  ListResponse,
  LoginResponse,
  ManualDispatchPayload,
  ManualDispatchResponse,
  MarkAllNotificationsReadResponse,
  MarkNotificationReadResponse,
  MessageResponse,
  ParticipantAnnouncementView,
  PutIntakeQuestionsPayload,
  SendTestEmailPayload,
  SendTestEmailView,
  SpeakerPortfolioView,
  SpeakerSubmissionView,
  StaffEventSummaryView,
  SyncCheckInsPayload,
  SyncCheckInsResponse,
  TotpEnableResponse,
  TotpSetupResponse,
  UpdateEventRecapPayload,
  UpdateMeProfilePayload,
  UpdateSpeakerResourcesPayload,
  UserNotificationListResponse,
  UserView,
} from '../types/api';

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
type AdminMfaRequiredHandler = () => void;
let adminMfaRequiredHandler: AdminMfaRequiredHandler | null = null;
type OfflineCheckInClearHandler = () => Promise<void> | void;
let offlineCheckInClearHandler: OfflineCheckInClearHandler | null = null;

export function setUnauthorizedHandler(handler: UnauthorizedHandler | null): void {
  unauthorizedHandler = handler;
}

export function setAdminMfaRequiredHandler(handler: AdminMfaRequiredHandler | null): void {
  adminMfaRequiredHandler = handler;
}

export function setOfflineCheckInClearHandler(handler: OfflineCheckInClearHandler | null): void {
  offlineCheckInClearHandler = handler;
}

export function triggerOfflineCheckInClear(): void {
  try {
    void offlineCheckInClearHandler?.();
  } catch {
    // Best-effort local encrypted cache wipe.
  }
}

export function notifyUnauthorized(): void {
  clearCsrfToken();
  purgeLegacyAuthStorage();
  clearAvatarCache();
  triggerOfflineCheckInClear();
  unauthorizedHandler?.();
}

const STATE_CHANGING_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);

export interface ApiRequestOptions {
  method?: 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE';
  body?: unknown;
  headers?: Record<string, string>;
  query?: Record<string, string | number | boolean | undefined | null>;
  signal?: AbortSignal;
  /** Skip triggering the global 401 handler (e.g. during login/refresh probes). */
  skipAuthRedirect?: boolean;
  /** Enable Retry-After backoff on 408 / 429 / 503 (defaults true for GET or idempotent POSTs when set). */
  retryOnTransient?: boolean;
  maxAttempts?: number;
}

function isNonRetryableMutation(method: string, path: string): boolean {
  if (method === 'GET' || method === 'HEAD') return false;
  const cleanPath = path.replace(/\/+$/, '');
  if (cleanPath === '/api/v1/me/avatar' && (method === 'PUT' || method === 'DELETE')) {
    return true;
  }
  if (method === 'POST' && /^\/api\/v1\/me\/avatar\/uploads\/[^/]+\/abandon$/.test(cleanPath)) {
    return true;
  }
  if (method === 'POST' && cleanPath.startsWith('/api/v1/me/email-ownership/')) {
    return true;
  }
  if (
    cleanPath === '/api/v1/me/email-change' ||
    cleanPath === '/api/v1/me/email-change/confirm' ||
    cleanPath === '/api/v1/me/deactivate'
  ) {
    return true;
  }
  if (/^\/api\/v1\/admin\/events\/[^/]+\/banner$/.test(cleanPath) && (method === 'PUT' || method === 'DELETE')) {
    return true;
  }
  if (method === 'DELETE' && /^\/api\/v1\/admin\/events\/[^/]+$/.test(cleanPath)) {
    return true;
  }
  if (method === 'POST' && /^\/api\/v1\/admin\/events\/[^/]+\/clone$/.test(cleanPath)) {
    return true;
  }
  if (method === 'POST' && cleanPath.startsWith('/api/v1/admin/emails/')) {
    return true;
  }
  if (
    method === 'POST' &&
    (cleanPath === '/api/v1/auth/login' ||
      cleanPath === '/api/v1/auth/login/mfa' ||
      cleanPath.startsWith('/api/v1/me/mfa/') ||
      /^\/api\/v1\/admin\/events\/[^/]+\/announcements$/.test(cleanPath))
  ) {
    return true;
  }
  return false;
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
  const method = (options.method ?? 'GET').toUpperCase();
  const url = buildUrl(path, options.query);
  const nonRetryable = isNonRetryableMutation(method, path);
  const canRetry = nonRetryable ? false : (options.retryOnTransient ?? method === 'GET');
  const maxAttempts = nonRetryable ? 1 : Math.max(1, options.maxAttempts ?? (canRetry ? 3 : 1));
  const needsCsrf = STATE_CHANGING_METHODS.has(method);
  let csrfRetried = false;

  let attempt = 1;
  while (attempt <= maxAttempts) {
    const headers: Record<string, string> = {
      Accept: 'application/json',
      ...options.headers,
    };

    if (needsCsrf && !headers['X-CSRF-Token']) {
      const cached = csrfRetried ? null : getCachedCsrfToken();
      headers['X-CSRF-Token'] = cached ?? (await ensureCsrfToken(csrfRetried));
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
        credentials: 'include',
        headers,
        body: bodyStr,
        cache: 'no-store',
        signal: options.signal,
      });
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        throw err;
      }
      if (attempt < maxAttempts && canRetry) {
        await sleep(parseRetryAfterMs(null, attempt), options.signal);
        attempt += 1;
        continue;
      }
      throw new ApiError({
        status: 0,
        code: 'network_error',
        description: 'Could not connect to the server. Check your connection and try again.',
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
      const parsed = JSON.parse(text) as T;
      if (
        parsed &&
        typeof parsed === 'object' &&
        'csrf_token' in parsed &&
        typeof (parsed as { csrf_token?: unknown }).csrf_token === 'string'
      ) {
        setCsrfToken((parsed as { csrf_token: string }).csrf_token);
      }
      return parsed;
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
      attempt += 1;
      continue;
    }

    const body = await parseErrorBody(res);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || `Request failed (${res.status})`;

    // If a concurrent tab rotated the session cleanly, refresh CSRF once and retry before failing.
    if (res.status === 403 && code === 'csrf_invalid' && needsCsrf && !csrfRetried) {
      csrfRetried = true;
      clearCsrfToken();
      continue;
    }

    if (
      res.status === 401 &&
      !options.skipAuthRedirect &&
      code !== 'invalid_credentials' &&
      code !== 'invalid_mfa_code'
    ) {
      clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      unauthorizedHandler?.();
    }
    if (res.status === 403 && code === 'admin_mfa_enrollment_required') {
      adminMfaRequiredHandler?.();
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
    description: 'The service is temporarily unavailable.',
  });
}

function parseRawErrorBody(text: string): ErrorDetailBody | null {
  if (!text) return null;
  try {
    return JSON.parse(text) as ErrorDetailBody;
  } catch {
    return { description: text };
  }
}

function parseRetryAfterSeconds(header: string | null): number | null {
  if (!header) return null;
  const num = Number(header);
  if (Number.isFinite(num) && num >= 0) return num;
  const ts = Date.parse(header);
  if (Number.isFinite(ts)) {
    return Math.max(0, Math.ceil((ts - Date.now()) / 1000));
  }
  return null;
}

function extractUploadErrorPayload(
  errors: Record<string, unknown> | undefined,
): AvatarUploadErrorPayload | null {
  if (!errors || typeof errors.upload !== 'object' || errors.upload === null) {
    return null;
  }
  const upload = errors.upload as Record<string, unknown>;
  if (typeof upload.attempt_id !== 'string' || !upload.attempt_id) {
    return null;
  }
  return {
    attempt_id: upload.attempt_id,
    upload_expires_at:
      typeof upload.upload_expires_at === 'string' ? upload.upload_expires_at : undefined,
    state: typeof upload.state === 'string' ? upload.state : undefined,
    retry: typeof upload.retry === 'string' ? upload.retry : undefined,
  };
}

export type AvatarUploadOutcome =
  | { kind: 'success'; user: UserView; etag: string | null }
  | { kind: 'aborted' }
  | { kind: 'version_conflict'; error: ApiError }
  | { kind: 'in_progress'; error: ApiError; pendingUpload: AvatarUploadErrorPayload | null }
  | { kind: 'rate_limited'; error: ApiError; retryAfterSeconds: number | null }
  | { kind: 'retired_failure'; error: ApiError; attemptId: string }
  | { kind: 'validation_rejected'; error: ApiError }
  | { kind: 'unauthorized'; error: ApiError }
  | { kind: 'forbidden'; error: ApiError }
  | { kind: 'uncertain'; error: ApiError };

export interface UploadAvatarOptions {
  file: File;
  avatarVersion: string;
  attemptId: string;
  onProgress?: (percent: number) => void;
  onUploadBytesComplete?: () => void;
  signal?: AbortSignal;
}

export async function uploadAvatarFile(options: UploadAvatarOptions): Promise<AvatarUploadOutcome> {
  const path = '/api/v1/me/avatar';
  if (!isSafeSameOriginApiUrl(path)) {
    return {
      kind: 'validation_rejected',
      error: new ApiError({
        status: 400,
        code: 'invalid_request',
        description: 'The image upload path is invalid.',
      }),
    };
  }

  if (options.signal?.aborted) {
    return { kind: 'aborted' };
  }

  let csrfToken: string;
  try {
    csrfToken = await ensureCsrfToken();
  } catch (err) {
    return {
      kind: 'uncertain',
      error: new ApiError({
        status: 0,
        code: 'network_error',
        description:
          err instanceof Error
            ? err.message
            : 'Could not initialize security token before upload.',
      }),
    };
  }

  if (options.signal?.aborted) {
    return { kind: 'aborted' };
  }

  return new Promise<AvatarUploadOutcome>((resolve) => {
    const xhr = new XMLHttpRequest();
    xhr.withCredentials = true;
    let settled = false;

    const cleanup = () => {
      options.signal?.removeEventListener('abort', onSignalAbort);
    };

    const finish = (outcome: AvatarUploadOutcome) => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(outcome);
    };

    const onSignalAbort = () => {
      xhr.abort();
    };

    options.signal?.addEventListener('abort', onSignalAbort, { once: true });

    xhr.open('PUT', path, true);
    xhr.setRequestHeader('Accept', 'application/json');
    xhr.setRequestHeader('X-CSRF-Token', csrfToken);
    xhr.setRequestHeader('If-Match', `"avatar-${options.avatarVersion}"`);
    xhr.setRequestHeader('Upload-Attempt-ID', options.attemptId);

    xhr.upload.onprogress = (evt) => {
      if (evt.lengthComputable && evt.total > 0) {
        const pct = Math.min(100, Math.round((evt.loaded / evt.total) * 100));
        options.onProgress?.(pct);
        if (pct >= 100) {
          options.onUploadBytesComplete?.();
        }
      }
    };

    xhr.upload.onload = () => {
      options.onProgress?.(100);
      options.onUploadBytesComplete?.();
    };

    xhr.onabort = () => {
      finish({ kind: 'aborted' });
    };

    xhr.onerror = () => {
      finish({
        kind: 'uncertain',
        error: new ApiError({
          status: 0,
          code: 'network_error',
          description: 'Could not connect to the server while uploading the image. Check its status.',
        }),
      });
    };

    xhr.ontimeout = () => {
      finish({
        kind: 'uncertain',
        error: new ApiError({
          status: 408,
          code: 'http_408',
          description: 'The image upload timed out. Check its status.',
        }),
      });
    };

    xhr.onload = () => {
      const requestId = xhr.getResponseHeader('x-request-id');
      const retryAfterSeconds = parseRetryAfterSeconds(xhr.getResponseHeader('retry-after'));
      const etag = xhr.getResponseHeader('etag');

      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          const parsed = JSON.parse(xhr.responseText) as UserView;
          if (!parsed || typeof parsed !== 'object' || typeof parsed.id !== 'string') {
            throw new Error('Malformed UserView');
          }
          finish({ kind: 'success', user: parsed, etag });
          return;
        } catch {
          finish({
            kind: 'uncertain',
            error: new ApiError({
              status: xhr.status,
              code: 'invalid_response',
              description: 'The server returned an invalid response. Check the current status.',
              requestId,
            }),
          });
          return;
        }
      }

      const body = parseRawErrorBody(xhr.responseText);
      const code = body?.error || `http_${xhr.status}`;
      const description = body?.description || `Request failed (${xhr.status})`;
      const apiError = new ApiError({
        status: xhr.status,
        code,
        description,
        errors: body?.errors,
        requestId,
        retryAfterSeconds,
      });

      if (xhr.status === 401) {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        unauthorizedHandler?.();
        finish({ kind: 'unauthorized', error: apiError });
        return;
      }

      if (xhr.status === 403) {
        finish({ kind: 'forbidden', error: apiError });
        return;
      }

      if (xhr.status === 412) {
        finish({ kind: 'version_conflict', error: apiError });
        return;
      }

      if (xhr.status === 429) {
        finish({ kind: 'rate_limited', error: apiError, retryAfterSeconds });
        return;
      }

      if (xhr.status === 409) {
        const uploadPayload = extractUploadErrorPayload(body?.errors);
        if (code === 'avatar_upload_in_progress') {
          finish({ kind: 'in_progress', error: apiError, pendingUpload: uploadPayload });
          return;
        }
        if (code === 'avatar_upload_expired' || code === 'avatar_upload_retired') {
          finish({
            kind: 'retired_failure',
            error: apiError,
            attemptId: uploadPayload?.attempt_id ?? options.attemptId,
          });
          return;
        }
        if (code === 'avatar_already_committed') {
          finish({ kind: 'uncertain', error: apiError });
          return;
        }
        finish({ kind: 'validation_rejected', error: apiError });
        return;
      }

      if (xhr.status === 400 || xhr.status === 413 || xhr.status === 415 || xhr.status === 428) {
        finish({ kind: 'validation_rejected', error: apiError });
        return;
      }

      if (xhr.status === 503) {
        const uploadPayload = extractUploadErrorPayload(body?.errors);
        if (uploadPayload?.state === 'retired') {
          finish({
            kind: 'retired_failure',
            error: apiError,
            attemptId: uploadPayload.attempt_id,
          });
          return;
        }
        finish({ kind: 'uncertain', error: apiError });
        return;
      }

      finish({ kind: 'uncertain', error: apiError });
    };

    const formData = new FormData();
    formData.append('file', options.file);
    xhr.send(formData);
  });
}

export function deleteMyAvatar(avatarVersion: string): Promise<UserView> {
  return apiFetch<UserView>('/api/v1/me/avatar', {
    method: 'DELETE',
    headers: {
      'If-Match': `"avatar-${avatarVersion}"`,
    },
  });
}

export function getAvatarUploadStatus(attemptId: string): Promise<AvatarUploadStatusView> {
  return apiFetch<AvatarUploadStatusView>(
    `/api/v1/me/avatar/uploads/${encodeURIComponent(attemptId)}`,
  );
}

export function abandonAvatarUpload(
  attemptId: string,
  avatarVersion: string,
): Promise<AvatarUploadStatusView> {
  return apiFetch<AvatarUploadStatusView>(
    `/api/v1/me/avatar/uploads/${encodeURIComponent(attemptId)}/abandon`,
    {
      method: 'POST',
      headers: {
        'If-Match': `"avatar-${avatarVersion}"`,
      },
    },
  );
}

export function requestEmailOwnershipVerification(currentPassword: string): Promise<MessageResponse> {
  return apiFetch<MessageResponse>('/api/v1/me/email-ownership/requests', {
    method: 'POST',
    body: { current_password: currentPassword },
  });
}

export function confirmEmailOwnership(token: string): Promise<EmailOwnershipConfirmResponse> {
  return apiFetch<EmailOwnershipConfirmResponse>('/api/v1/me/email-ownership/confirm', {
    method: 'POST',
    body: { token },
  });
}

export function getAdminEmailOwnershipSettings(
  signal?: AbortSignal,
): Promise<AdminEmailOwnershipSettingsView> {
  return apiFetch<AdminEmailOwnershipSettingsView>('/api/v1/admin/settings/email-ownership', {
    signal,
  });
}

export function updateAdminEmailOwnershipSettings(
  payload: AdminEmailOwnershipSettingsPatchPayload,
): Promise<AdminEmailOwnershipSettingsView> {
  return apiFetch<AdminEmailOwnershipSettingsView>('/api/v1/admin/settings/email-ownership', {
    method: 'PATCH',
    body: payload,
  });
}

export function getMyEmailOwnershipPolicy(
  signal?: AbortSignal,
): Promise<EmailOwnershipPolicyView> {
  return apiFetch<EmailOwnershipPolicyView>('/api/v1/me/email-ownership-policy', {
    signal,
  });
}

// ============================================================================
// Wave 2: Event Cover Banners (Finding 7)
// ============================================================================

export interface UploadEventBannerOptions {
  eventId: string;
  file: File;
  bannerVersion: string;
  attemptId: string;
  signal?: AbortSignal;
}

export async function uploadEventBanner(
  options: UploadEventBannerOptions,
): Promise<AdminEventView> {
  const path = `/api/v1/admin/events/${encodeURIComponent(options.eventId)}/banner`;
  if (!isSafeSameOriginApiUrl(path)) {
    throw new ApiError({
      status: 400,
      code: 'invalid_request',
      description: 'The event cover upload path is invalid.',
    });
  }

  const headers: Record<string, string> = {
    Accept: 'application/json',
    'If-Match': `"banner-${options.bannerVersion}"`,
    'Upload-Attempt-ID': options.attemptId,
    'X-CSRF-Token': await ensureCsrfToken(),
  };

  const formData = new FormData();
  formData.append('file', options.file);

  let res: Response;
  try {
    res = await fetch(path, {
      method: 'PUT',
      credentials: 'include',
      headers,
      body: formData,
      signal: options.signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description: 'Could not connect to the server while uploading the event cover. Try again.',
    });
  }

  if (res.ok) {
    return (await res.json()) as AdminEventView;
  }

  const requestId = res.headers.get('x-request-id');
  const retryAfterSeconds = parseRetryAfterSeconds(res.headers.get('retry-after'));
  const body = await parseErrorBody(res);
  const code = body?.error || (res.status === 412 ? 'precondition_failed' : `http_${res.status}`);
  const description = body?.description || `Request failed (${res.status})`;

  if (res.status === 401) {
    clearCsrfToken();
    purgeLegacyAuthStorage();
    clearAvatarCache();
    unauthorizedHandler?.();
  }

  throw new ApiError({
    status: res.status,
    code,
    description,
    errors: body?.errors,
    requestId,
    retryAfterSeconds,
  });
}

export function deleteEventBanner(
  eventId: string,
  bannerVersion: string,
): Promise<AdminEventView> {
  return apiFetch<AdminEventView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/banner`,
    {
      method: 'DELETE',
      headers: {
        'If-Match': `"banner-${bannerVersion}"`,
      },
    },
  );
}

export async function fetchDraftBannerBlobUrl(
  bannerUrl: string,
  signal?: AbortSignal,
): Promise<string | null> {
  if (!isSafeSameOriginApiUrl(bannerUrl)) {
    return null;
  }
  const headers: Record<string, string> = {
    Accept: 'image/webp,image/*,*/*;q=0.8',
  };
  const res = await fetch(bannerUrl, {
    method: 'GET',
    credentials: 'include',
    headers,
    signal,
  });
  if (!res.ok) {
    if (res.status === 401) {
      clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      unauthorizedHandler?.();
    }
    return null;
  }
  const blob = await res.blob();
  return URL.createObjectURL(blob);
}

// ============================================================================
// Wave 2: Verified Email Change & Account Deactivation (Finding 8)
// ============================================================================

export function requestEmailChange(
  currentPassword: string,
  newEmail: string,
): Promise<EmailChangeRequestResponse> {
  return apiFetch<EmailChangeRequestResponse>('/api/v1/me/email-change', {
    method: 'POST',
    skipAuthRedirect: true,
    body: {
      current_password: currentPassword,
      new_email: newEmail,
    },
  });
}

export function confirmEmailChange(token: string): Promise<LoginResponse> {
  return apiFetch<LoginResponse>('/api/v1/me/email-change/confirm', {
    method: 'POST',
    body: { token },
  });
}

export function cancelEmailChange(): Promise<UserView> {
  return apiFetch<UserView>('/api/v1/me/email-change', {
    method: 'DELETE',
  });
}

export function deactivateMyAccount(
  currentPassword: string,
  reason?: string | null,
): Promise<MessageResponse> {
  const trimmedReason = reason?.trim() ?? '';
  return apiFetch<MessageResponse>('/api/v1/me/deactivate', {
    method: 'POST',
    skipAuthRedirect: true,
    body: {
      current_password: currentPassword,
      ...(trimmedReason ? { reason: trimmedReason } : {}),
    },
  });
}

// ============================================================================
// Wave 2: One-Click Event Cloning (Finding 9)
// ============================================================================

export function cloneAdminEvent(
  eventId: string,
  payload: CloneEventPayload,
): Promise<AdminEventView> {
  return apiFetch<AdminEventView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/clone`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export function deleteAdminEvent(eventId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}`,
    {
      method: 'DELETE',
    },
  );
}

// ============================================================================
// Wave 2: CSV Roster Export & Speaker Revocation / Revision (Finding 10)
// ============================================================================

function extractFilenameFromContentDisposition(header: string | null): string | null {
  if (!header) return null;
  const utf8Match = /filename\*=UTF-8''([^;\s]+)/i.exec(header);
  if (utf8Match?.[1]) {
    try {
      return decodeURIComponent(utf8Match[1]);
    } catch {
      // ignore malformed URI encoding and fall back to standard filename
    }
  }
  const quotedMatch = /filename="([^"]+)"/i.exec(header);
  if (quotedMatch?.[1]) {
    return quotedMatch[1];
  }
  const plainMatch = /filename=([^;\s]+)/i.exec(header);
  return plainMatch?.[1] ?? null;
}

export async function downloadApiFile(
  path: string,
  fallbackFilename: string,
  options: {
    query?: ApiRequestOptions['query'];
    accept?: string;
    signal?: AbortSignal;
  } = {},
): Promise<void> {
  const url = buildUrl(path, options.query);
  if (!isSafeSameOriginApiUrl(url)) {
    throw new ApiError({
      status: 400,
      code: 'invalid_request',
      description: 'The file download path is invalid.',
    });
  }

  const headers: Record<string, string> = {
    Accept: options.accept ?? 'text/csv, application/octet-stream, */*',
  };

  let res: Response;
  try {
    res = await fetch(url, {
      method: 'GET',
      credentials: 'include',
      headers,
      signal: options.signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description: 'Could not connect to the server to download the file.',
    });
  }

  if (!res.ok) {
    const requestId = res.headers.get('x-request-id');
    const retryAfterSeconds = parseRetryAfterSeconds(res.headers.get('retry-after'));
    const body = await parseErrorBody(res);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || `File download failed (${res.status})`;

    if (res.status === 401) {
      clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      unauthorizedHandler?.();
    }

    throw new ApiError({
      status: res.status,
      code,
      description,
      errors: body?.errors,
      requestId,
      retryAfterSeconds,
    });
  }

  const blob = await res.blob();
  const filename =
    extractFilenameFromContentDisposition(res.headers.get('content-disposition')) ||
    fallbackFilename;

  const blobUrl = URL.createObjectURL(blob);
  try {
    const link = document.createElement('a');
    link.href = blobUrl;
    link.download = filename;
    document.body.appendChild(link);
    link.click();
    link.remove();
  } finally {
    window.setTimeout(() => {
      URL.revokeObjectURL(blobUrl);
    }, 0);
  }
}

export function revokeAdminSpeakerSubmission(
  submissionId: string,
  reviewNote: string,
): Promise<AdminSpeakerSubmissionView> {
  return apiFetch<AdminSpeakerSubmissionView>(
    `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}/revoke`,
    {
      method: 'POST',
      body: { review_note: reviewNote },
    },
  );
}

export function requestSpeakerSubmissionChanges(
  submissionId: string,
  reviewNote: string,
): Promise<AdminSpeakerSubmissionView> {
  return apiFetch<AdminSpeakerSubmissionView>(
    `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}/request-changes`,
    {
      method: 'POST',
      body: { review_note: reviewNote },
    },
  );
}

export function resubmitMySpeakerSubmission(
  submissionId: string,
): Promise<SpeakerSubmissionView> {
  return apiFetch<SpeakerSubmissionView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/resubmit`,
    {
      method: 'POST',
      body: {},
    },
  );
}

// ============================================================================
// Wave 2: System Health Dashboard & Unified Admin Audit Log (Finding 11)
// ============================================================================

export function getAdminOpsHealth(signal?: AbortSignal): Promise<AdminOpsHealthView> {
  return apiFetch<AdminOpsHealthView>('/api/v1/admin/ops/health', { signal });
}

export function getAdminAuditLogs(
  query: AdminAuditLogQueryParams,
  signal?: AbortSignal,
): Promise<ListResponse<AdminAuditLogView>> {
  return apiFetch<ListResponse<AdminAuditLogView>>('/api/v1/admin/audit-logs', {
    query: {
      action: query.action || undefined,
      target_type: query.target_type || undefined,
      actor_id: query.actor_id || undefined,
      target_id: query.target_id || undefined,
      from: query.from || undefined,
      to: query.to || undefined,
      page: query.page,
      page_size: query.page_size,
    },
    signal,
  });
}

// ============================================================================
// Wave 2: Admin Manual Email Dispatch & Template Test Console (Finding 14)
// ============================================================================

export function previewAdminEmail(
  payload: EmailPreviewPayload,
  signal?: AbortSignal,
): Promise<EmailPreviewView> {
  return apiFetch<EmailPreviewView>('/api/v1/admin/emails/preview', {
    method: 'POST',
    body: payload,
    signal,
  });
}

export function sendAdminTestEmail(
  payload: SendTestEmailPayload,
): Promise<SendTestEmailView> {
  return apiFetch<SendTestEmailView>('/api/v1/admin/emails/send-test', {
    method: 'POST',
    body: payload,
  });
}

export function dispatchAdminManualEmail(
  payload: ManualDispatchPayload,
): Promise<ManualDispatchResponse> {
  return apiFetch<ManualDispatchResponse>('/api/v1/admin/emails/dispatch', {
    method: 'POST',
    body: payload,
  });
}

export function resendAdminEmailNotification(
  notificationId: string,
): Promise<AdminEmailView> {
  return apiFetch<AdminEmailView>(
    `/api/v1/admin/email-notifications/${encodeURIComponent(notificationId)}/resend`,
    {
      method: 'POST',
    },
  );
}

// ============================================================================
// Wave 3 Finding 19: TOTP MFA
// ============================================================================

export function setupTotpMfa(currentPassword: string): Promise<TotpSetupResponse> {
  return apiFetch<TotpSetupResponse>('/api/v1/me/mfa/totp/setup', {
    method: 'POST',
    body: { current_password: currentPassword },
  });
}

export function enableTotpMfa(code: string): Promise<TotpEnableResponse> {
  return apiFetch<TotpEnableResponse>('/api/v1/me/mfa/totp/enable', {
    method: 'POST',
    body: { code },
  });
}

export function disableTotpMfa(payload: {
  current_password: string;
  code?: string | null;
  recovery_code?: string | null;
}): Promise<LoginResponse> {
  return apiFetch<LoginResponse>('/api/v1/me/mfa/totp/disable', {
    method: 'POST',
    body: payload,
  });
}

// ============================================================================
// Wave 3 Finding 18: Speaker Profile Defaults & Public Portfolio
// ============================================================================

export function updateMyProfile(payload: UpdateMeProfilePayload): Promise<UserView> {
  return apiFetch<UserView>('/api/v1/me', {
    method: 'PATCH',
    body: payload,
  });
}

export function getSpeakerPortfolio(
  speakerId: string,
  signal?: AbortSignal,
): Promise<SpeakerPortfolioView> {
  return apiFetch<SpeakerPortfolioView>(
    `/api/v1/speakers/${encodeURIComponent(speakerId)}`,
    { signal },
  );
}

// ============================================================================
// Wave 3 Finding 15: Organizer Event Announcements & Participant Broadcasts
// ============================================================================

export function createAdminEventAnnouncement(
  eventId: string,
  payload: CreateAnnouncementPayload,
): Promise<AdminAnnouncementView> {
  return apiFetch<AdminAnnouncementView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/announcements`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export function listAdminEventAnnouncements(
  eventId: string,
  params?: { page?: number; page_size?: number; signal?: AbortSignal },
): Promise<ListResponse<AdminAnnouncementView>> {
  return apiFetch<ListResponse<AdminAnnouncementView>>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/announcements`,
    {
      method: 'GET',
      query: { page: params?.page, page_size: params?.page_size },
      signal: params?.signal,
    },
  );
}

export function listEventAnnouncements(
  eventId: string,
  params?: { page?: number; page_size?: number; signal?: AbortSignal },
): Promise<ListResponse<ParticipantAnnouncementView>> {
  return apiFetch<ListResponse<ParticipantAnnouncementView>>(
    `/api/v1/events/${encodeURIComponent(eventId)}/announcements`,
    {
      method: 'GET',
      query: { page: params?.page, page_size: params?.page_size },
      signal: params?.signal,
    },
  );
}

// ============================================================================
// Wave 3 Finding 20: Transactional Batch Attendee Review (API-116)
// ============================================================================

export function batchReviewAdminRegistrations(
  eventId: string,
  payload: BatchReviewRegistrationsPayload,
): Promise<BatchReviewRegistrationsView> {
  return apiFetch<BatchReviewRegistrationsView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/registrations/batch-review`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

// ============================================================================
// Wave 4 Finding 23: Scoped Event Staff Management & Caller Staff Events
// ============================================================================

export function listAdminEventStaff(
  eventId: string,
  params?: { status?: 'active' | 'revoked' | 'all'; page?: number; page_size?: number; signal?: AbortSignal },
): Promise<AdminEventStaffListResponse> {
  return apiFetch<AdminEventStaffListResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/staff`,
    {
      method: 'GET',
      query: {
        status: params?.status,
        page: params?.page,
        page_size: params?.page_size,
      },
      signal: params?.signal,
    },
  );
}

export function assignAdminEventStaff(
  eventId: string,
  payload: AssignEventStaffPayload,
): Promise<AdminEventStaffView> {
  return apiFetch<AdminEventStaffView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/staff`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export function revokeAdminEventStaff(
  eventId: string,
  staffId: string,
): Promise<AdminEventStaffView> {
  return apiFetch<AdminEventStaffView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/staff/${encodeURIComponent(staffId)}/revoke`,
    {
      method: 'POST',
      body: {},
    },
  );
}

export function listMyStaffEvents(
  params?: ListMyStaffEventsParams & { signal?: AbortSignal },
): Promise<ListResponse<StaffEventSummaryView>> {
  return apiFetch<ListResponse<StaffEventSummaryView>>('/api/v1/me/staff-events', {
    method: 'GET',
    query: {
      status: params?.status,
      staff_role: params?.staff_role,
      q: params?.q,
      sort: params?.sort,
      page: params?.page,
      page_size: params?.page_size,
    },
    signal: params?.signal,
  });
}

// ============================================================================
// Wave 4 Finding 24: Email Deliverability & Suppressions
// ============================================================================

export function listAdminEmailSuppressions(
  params?: ListEmailSuppressionsParams & { signal?: AbortSignal },
): Promise<EmailSuppressionListResponse> {
  return apiFetch<EmailSuppressionListResponse>('/api/v1/admin/email-suppressions', {
    method: 'GET',
    query: {
      status: params?.status,
      reason: params?.reason,
      q: params?.q,
      page: params?.page,
      page_size: params?.page_size,
    },
    signal: params?.signal,
  });
}

export function liftAdminEmailSuppression(
  suppressionId: string,
  payload: LiftEmailSuppressionPayload,
): Promise<EmailSuppressionView> {
  return apiFetch<EmailSuppressionView>(
    `/api/v1/admin/email-suppressions/${encodeURIComponent(suppressionId)}/lift`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

// ============================================================================
// Wave 4 Finding 25: User In-App Notification Center (API-125..127)
// ============================================================================

export function listMyNotifications(
  params?: ListMyNotificationsParams & { signal?: AbortSignal },
): Promise<UserNotificationListResponse> {
  return apiFetch<UserNotificationListResponse>('/api/v1/me/notifications', {
    method: 'GET',
    query: {
      unread_only: params?.unread_only,
      page: params?.page,
      page_size: params?.page_size,
    },
    signal: params?.signal,
  });
}

export function markNotificationRead(
  notificationId: string,
): Promise<MarkNotificationReadResponse> {
  return apiFetch<MarkNotificationReadResponse>(
    `/api/v1/me/notifications/${encodeURIComponent(notificationId)}/read`,
    { method: 'POST' },
  );
}

export function markAllNotificationsRead(): Promise<MarkAllNotificationsReadResponse> {
  return apiFetch<MarkAllNotificationsReadResponse>('/api/v1/me/notifications/read-all', {
    method: 'POST',
  });
}

// ============================================================================
// Wave 4 Finding 27: Knowledge Hub & Verifiable Certificates (API-128..131)
// ============================================================================

export function updateAdminEventRecap(
  eventId: string,
  payload: UpdateEventRecapPayload,
): Promise<AdminEventView> {
  return apiFetch<AdminEventView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/recap`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function updateMySubmissionResources(
  submissionId: string,
  payload: UpdateSpeakerResourcesPayload,
): Promise<SpeakerSubmissionView> {
  return apiFetch<SpeakerSubmissionView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/resources`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function issueMyCertificate(
  participationId: string,
): Promise<CertificateOwnerView> {
  return apiFetch<CertificateOwnerView>(
    `/api/v1/me/participations/${encodeURIComponent(participationId)}/certificate`,
    {
      method: 'POST',
      retryOnTransient: false,
    },
  );
}

export function verifyPublicCertificate(
  certificateCode: string,
  signal?: AbortSignal,
): Promise<CertificatePublicView> {
  return apiFetch<CertificatePublicView>(
    `/api/v1/certificates/${encodeURIComponent(certificateCode)}`,
    {
      method: 'GET',
      signal,
    },
  );
}

// ============================================================================
// Wave 4 Finding 29: Custom Intake Questions (API-132..133)
// ============================================================================

export function getAdminEventIntakeQuestions(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminIntakeQuestionsResponse> {
  return apiFetch<AdminIntakeQuestionsResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/intake-questions`,
    { method: 'GET', signal },
  );
}

export function putAdminEventIntakeQuestions(
  eventId: string,
  payload: PutIntakeQuestionsPayload,
): Promise<AdminIntakeQuestionsResponse> {
  return apiFetch<AdminIntakeQuestionsResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/intake-questions`,
    {
      method: 'PUT',
      body: payload,
    },
  );
}

// ============================================================================
// Wave 4 Finding 30: Offline Check-In Pack & Reconciliation Sync (API-134..135)
// ============================================================================

export function getEventCheckInPack(
  eventId: string,
  signal?: AbortSignal,
): Promise<CheckInPackResponse> {
  return apiFetch<CheckInPackResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-in-pack`,
    {
      method: 'GET',
      retryOnTransient: false,
      signal,
    },
  );
}

export function syncEventCheckIns(
  eventId: string,
  payload: SyncCheckInsPayload,
): Promise<SyncCheckInsResponse> {
  return apiFetch<SyncCheckInsResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/sync`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}
