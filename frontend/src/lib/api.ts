import { ApiError } from './apiError';
import { isSafeSameOriginApiUrl } from './avatarCache';
import {
  advanceSessionCsrfEpoch,
  clearCsrfToken,
  ensureCsrfToken,
  getCachedCsrfToken,
  getCsrfEpoch,
  setCsrfToken,
} from './csrf';
import {
  DEFAULT_SAFE_RETRY_CONFIG,
  computeBackoffDelayMs,
  isAbortError,
  isTransientHttpStatus,
  parseRetryAfterMs as parseHttpRetryAfterMs,
  parseRetryAfterSeconds as parseHttpRetryAfterSeconds,
  sleepWithAbort,
} from './httpRetry';
import { noteServerDate } from './offlineClock';
import {
  AccountContextBlockedError,
  confirmPreBootstrapResponse,
  isAccountContextMismatch,
  isCredentialErrorCode,
  mayRetryAfterCsrfInvalid,
  reportAccountContextMismatch,
  requestTransition,
  shouldResendGetAfterMismatch,
  trackRequest,
  withAccountContext,
  withReadAccountContext,
  type AccountContextRequest,
} from './requestIdentity';

export { ApiError } from './apiError';
import type {
  AdminAnnouncementView,
  AdminAuditLogQueryParams,
  AdminAuditLogView,
  AdminEmailOwnershipSettingsPatchPayload,
  AdminEmailOwnershipSettingsView,
  AdminEmailView,
  AdminEventStaffListResponse,
  AdminEventStaffView,
  AdminEventSummaryView,
  AdminEventView,
  AdminIntakeQuestionsResponse,
  AdminOpsHealthView,
  AdminRegistrationView,
  AdminSpeakerSubmissionView,
  AdminTopicSpeakerInterestsResponse,
  AssignEventStaffPayload,
  AvatarUploadErrorPayload,
  AvatarUploadStatusView,
  ApproveRegistrationParams,
  BatchReviewRegistrationsPayload,
  BatchReviewRegistrationsView,
  CertificateOwnerView,
  CertificatePublicView,
  CheckInPackResponse,
  CloneEventPayload,
  CreateAnnouncementPayload,
  CreateReferralCodePayload,
  EmailChangeRequestResponse,
  EmailOwnershipConfirmResponse,
  EmailOwnershipPolicyView,
  EmailPreviewPayload,
  EmailPreviewView,
  EmailSuppressionListResponse,
  EmailSuppressionView,
  ErrorDetailBody,
  EventAttributionOverviewView,
  LiftEmailSuppressionPayload,
  LiftRestrictionResponse,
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
  RsvpReconfirmationAction,
  RsvpReconfirmationInspectView,
  RsvpReconfirmationResponseView,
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
  EventRecommendationsResponse,
  DirectoryConsentView,
  DirectoryListResponse,
  DirectoryQueryParams,
  TagSuggestionsResponse,
  UpsertDirectoryConsentPayload,
  UserNotificationListResponse,
  UserView,
  AcceptCoSpeakerPayload,
  ActiveSessionsListResponse,
  AdminAnalyticsOverviewView,
  AdminLiveEventAnalyticsView,
  PublicCommunityImpactView,
  CoSpeakerInviteView,
  CreateQuestionPayload,
  CreateSeriesPayload,
  CreateTopicRequestPayload,
  EventPresenceSummaryView,
  EventQuestionListResponse,
  EventQuestionView,
  EventReactionsSummaryView,
  EventSeriesDetailView,
  EventSeriesListResponse,
  EventSeriesView,
  EventVenueMapView,
  FinishPasskeyAuthenticationPayload,
  FinishPasskeyRegistrationPayload,
  InviteCoSpeakerPayload,
  MergeTopicRequestPayload,
  MergeTopicResponseView,
  ModerateQuestionPayload,
  ModerateTopicRequestPayload,
  MyBadgesResponse,
  MyCalendarFeedView,
  MyCoSpeakerInvitationView,
  MyEventRecapSummaryView,
  PasskeyAuthenticationOptionsResponse,
  PasskeyRegistrationOptionsResponse,
  PasskeyView,
  PasskeysListResponse,
  PersonalDataExportView,
  PresenceSurface,
  QuestionUpvoteResponseView,
  ReactionKind,
  ReferralCodeListResponse,
  ReferralCodeView,
  SessionRenewResponse,
  SimilarTopicsResponse,
  SpeakerInterestPayload,
  SpeakerOwnFeedbackSummaryView,
  UpdateReferralCodePayload,
  SubscriptionPreferenceView,
  SubscriptionsResponse,
  TopicRequestStatus,
  TopicRequestView,
  TopicSpeakerInterestMutationView,
  TopicVoteResponseView,
  UiHintsResponse,
  UpdateSeriesPayload,
  UpdateTopicRequestPayload,
  UpsertNotificationSubscriptionPayload,
  UpsertVenueMapPayload,
  UserEventRecapView,
  AdminEventLabChecklistView,
  ApplyLabChecklistTemplateRequest,
  CreateLabChecklistTemplateRequest,
  EventLabChecklistView,
  LabChecklistTemplateListResponse,
  LabChecklistTemplateView,
  ReplaceEventLabChecklistRequest,
  UpdateLabChecklistTemplateRequest,
} from '../types/api';

type AdminMfaRequiredHandler = () => void;
let adminMfaRequiredHandler: AdminMfaRequiredHandler | null = null;

export function setAdminMfaRequiredHandler(handler: AdminMfaRequiredHandler | null): void {
  adminMfaRequiredHandler = handler;
}

/**
 * A request found the session ended. Only the CSRF cache is dropped here; the transition
 * handler's bootstrap decides what happened and what the tab shows (ADR-multi-account 3.9.2).
 */
export function notifyUnauthorized(): void {
  clearCsrfToken();
  void requestTransition('unauthorized');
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
  /** Enable Retry-After backoff on 408 / 429 / 502 / 503 / 504 (defaults true for GET). */
  retryOnTransient?: boolean;
  maxAttempts?: number;
  /** Optional per-attempt timeout in milliseconds. */
  timeoutMs?: number;
  /**
   * Sent from the account transition overlay while this tab is blocked: the request speaks for
   * the browser's current identity instead of failing with `AccountContextBlockedError`.
   */
  accountOverlay?: boolean;
  /**
   * The identity this request must be sent for (offline check-in sync and discard: the records'
   * owner, ADR-multi-account 3.10.5). When the tab's identity differs, nothing is sent and the
   * call rejects with `AccountContextBlockedError`.
   */
  expectAccountContext?: string;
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
    cleanPath === '/api/v1/me/deactivate' ||
    cleanPath === '/api/v1/me/password' ||
    cleanPath === '/api/v1/me/oauth/google'
  ) {
    return true;
  }
  if (/^\/api\/v1\/admin\/events\/[^/]+\/banner$/.test(cleanPath) && (method === 'PUT' || method === 'DELETE')) {
    return true;
  }
  if (/^\/api\/v1\/admin\/sponsors\/[^/]+\/logo$/.test(cleanPath) && (method === 'PUT' || method === 'DELETE')) {
    return true;
  }
  if (
    /^\/api\/v1\/admin\/events\/[^/]+\/photos(\/[^/]+)?$/.test(cleanPath) &&
    (method === 'POST' || method === 'DELETE')
  ) {
    return true;
  }
  if (
    method === 'POST' &&
    (/^\/api\/v1\/events\/[^/]+\/photos\/[^/]+\/takedown-requests$/.test(cleanPath) ||
      /^\/api\/v1\/admin\/events\/[^/]+\/photo-takedown-requests\/[^/]+\/resolve$/.test(cleanPath) ||
      /^\/api\/v1\/admin\/events\/[^/]+\/kiosk\/(lock|unlock)$/.test(cleanPath) ||
      /^\/api\/v1\/admin\/events\/[^/]+\/check-ins(\/sync)?$/.test(cleanPath) ||
      /^\/api\/v1\/admin\/events\/[^/]+\/check-in\/participations\/[^/]+$/.test(cleanPath))
  ) {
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
  if (cleanPath.startsWith('/api/v1/admin/chatops/')) {
    return true;
  }
  if (
    method === 'POST' &&
    (/^\/api\/v1\/auth\/accounts\/(switch|remove|logout-all|regroup)$/.test(cleanPath) ||
      cleanPath === '/api/v1/me/offline-check-ins/discards')
  ) {
    return true;
  }
  if (
    method === 'POST' &&
    (cleanPath === '/api/v1/auth/login' ||
      cleanPath === '/api/v1/auth/login/mfa' ||
      cleanPath === '/api/v1/auth/passkeys/login/finish' ||
      cleanPath === '/api/v1/auth/oauth/google/start' ||
      cleanPath === '/api/v1/auth/register' ||
      cleanPath === '/api/v1/auth/resend-verification' ||
      cleanPath === '/api/v1/auth/forgot-password' ||
      cleanPath === '/api/v1/auth/reset-password' ||
      cleanPath === '/api/v1/auth/verify-email' ||
      cleanPath === '/api/v1/me/password/set' ||
      cleanPath === '/api/v1/me/oauth/google/link/start' ||
      cleanPath.startsWith('/api/v1/me/step-up/') ||
      cleanPath.startsWith('/api/v1/me/mfa/') ||
      /^\/api\/v1\/admin\/events\/[^/]+\/announcements$/.test(cleanPath))
  ) {
    return true;
  }
  return false;
}

const SESSION_PROMOTING_PATHS = new Set([
  '/api/v1/auth/login',
  '/api/v1/auth/login/mfa',
  '/api/v1/auth/passkeys/login/finish',
  '/api/v1/auth/renew',
  '/api/v1/auth/accounts/switch',
  '/api/v1/me/password',
  '/api/v1/me/password/set',
  '/api/v1/me/oauth/google',
  '/api/v1/me/mfa/totp/enable',
  '/api/v1/me/mfa/totp/disable',
  '/api/v1/me/email-change/confirm',
]);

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

async function parseErrorBody(res: Response): Promise<ErrorDetailBody | null> {
  return parseRawErrorBody(await res.text());
}

function extractBodyRetryAfterSeconds(body: ErrorDetailBody | null): number | null {
  const val = body?.errors && (body.errors as Record<string, unknown>).retry_after_seconds;
  if (typeof val === 'number' && Number.isFinite(val) && val > 0) {
    return Math.max(1, Math.ceil(val));
  }
  return null;
}

/**
 * GET for this tab's identity (ADR-multi-account 3.9.2): adds `X-Account-Context`, registers the
 * request so a transition can abort it, sends it again once when a pre-bootstrap answer belongs
 * to another identity, and once after a 409 `signed_in`/`signed_out` the page followed in place.
 */
export async function fetchWithAccountContext(
  url: string,
  init: Omit<RequestInit, 'headers' | 'method' | 'signal'> & { headers: Record<string, string> },
  signal?: AbortSignal,
): Promise<Response> {
  let echoRetried = false;
  let mismatchRetried = false;
  for (;;) {
    const identity = withReadAccountContext(init.headers);
    const tracked = trackRequest('GET', signal);
    let res: Response;
    try {
      res = await fetch(url, {
        ...init,
        method: 'GET',
        headers: identity.headers,
        signal: tracked.signal,
      });
    } catch (err) {
      if (tracked.abortedForTransition && !signal?.aborted) {
        throw new AccountContextBlockedError();
      }
      throw err;
    } finally {
      tracked.release();
    }
    if (
      identity.preBootstrap &&
      !echoRetried &&
      (await confirmPreBootstrapResponse(res, identity)) === 'retry'
    ) {
      echoRetried = true;
      continue;
    }
    if (res.status === 409 && !mismatchRetried) {
      const body = parseRawErrorBody(await res.clone().text());
      if (isAccountContextMismatch(res.status, body?.error)) {
        reportAccountContextMismatch(res.status, body);
        if (await shouldResendGetAfterMismatch(body, identity.sentContext)) {
          mismatchRetried = true;
          continue;
        }
      }
    }
    return res;
  }
}

export async function apiFetch<T>(path: string, options: ApiRequestOptions = {}): Promise<T> {
  const method = (options.method ?? 'GET').toUpperCase();
  const cleanPath = path.replace(/\/+$/, '');
  const url = buildUrl(path, options.query);
  const nonRetryable = isNonRetryableMutation(method, path);
  const canRetry = nonRetryable ? false : (options.retryOnTransient ?? method === 'GET');
  const maxAttempts = nonRetryable ? 1 : Math.max(1, options.maxAttempts ?? (canRetry ? 3 : 1));
  const needsCsrf = STATE_CHANGING_METHODS.has(method);
  const deadlineAt = canRetry ? Date.now() + DEFAULT_SAFE_RETRY_CONFIG.overallDeadlineMs : null;
  const { initialBackoffMs, backoffMultiplier, jitterMaxMs } = DEFAULT_SAFE_RETRY_CONFIG;
  let csrfRetried = false;
  let echoRetried = false;
  let mismatchRetried = false;

  let attempt = 1;
  while (attempt <= maxAttempts) {
    if (options.signal?.aborted) {
      throw new DOMException('Aborted', 'AbortError');
    }

    if (deadlineAt !== null && Date.now() >= deadlineAt) {
      throw new ApiError({
        status: 408,
        code: 'request_timeout',
        description: 'The request timed out before completing.',
      });
    }

    const baseHeaders: Record<string, string> = {
      Accept: 'application/json',
      ...options.headers,
    };

    if (canRetry && attempt >= 2 && !baseHeaders['X-Auth-Attempt']) {
      baseHeaders['X-Auth-Attempt'] = String(attempt);
    }

    // Mutations wait for the first bootstrap; GETs never wait (ADR-multi-account 3.9.2).
    const pendingIdentity = withAccountContext(baseHeaders, {
      method,
      overlay: options.accountOverlay,
    });
    const identity: AccountContextRequest =
      pendingIdentity instanceof Promise ? await pendingIdentity : pendingIdentity;
    if (
      options.expectAccountContext !== undefined &&
      identity.sentContext !== options.expectAccountContext
    ) {
      throw new AccountContextBlockedError();
    }
    const headers = identity.headers;
    const requestEpoch = getCsrfEpoch();

    if (needsCsrf && !headers['X-CSRF-Token']) {
      headers['X-CSRF-Token'] =
        getCachedCsrfToken() ?? (await ensureCsrfToken(false, { signal: options.signal }));
    }

    let bodyStr: string | undefined;
    if (options.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      bodyStr = JSON.stringify(options.body);
    }

    const remainingDeadlineMs = deadlineAt !== null ? Math.max(1, deadlineAt - Date.now()) : null;
    const configuredTimeoutMs =
      options.timeoutMs ?? (canRetry ? DEFAULT_SAFE_RETRY_CONFIG.attemptTimeoutMs : undefined);
    const effectiveTimeoutMs =
      configuredTimeoutMs !== undefined && remainingDeadlineMs !== null
        ? Math.min(configuredTimeoutMs, remainingDeadlineMs)
        : (configuredTimeoutMs ?? remainingDeadlineMs ?? undefined);

    const attemptController = new AbortController();
    let timedOut = false;
    const onCallerAbort = () => attemptController.abort();
    options.signal?.addEventListener('abort', onCallerAbort, { once: true });
    const timeoutId =
      effectiveTimeoutMs !== undefined
        ? window.setTimeout(() => {
            timedOut = true;
            attemptController.abort();
          }, effectiveTimeoutMs)
        : null;
    const tracked = trackRequest(method, attemptController.signal);

    let result: { res: Response; text: string } | { retryDelayMs: number };
    try {
      const res = await fetch(url, {
        method,
        credentials: 'include',
        headers,
        body: bodyStr,
        cache: 'no-store',
        signal: tracked.signal,
      });

      let retryDelayMs = null;
      if (canRetry && attempt < maxAttempts && isTransientHttpStatus(res.status)) {
        const retryAfterMs = parseHttpRetryAfterMs(res.headers.get('retry-after'));
        let waitMs: number;
        if (res.status === 429) {
          waitMs = retryAfterMs === null
            ? computeBackoffDelayMs(attempt, 1000, 2, 300)
            : retryAfterMs + Math.floor(Math.random() * 150);
        } else {
          waitMs = retryAfterMs ?? computeBackoffDelayMs(attempt, initialBackoffMs, backoffMultiplier, jitterMaxMs);
        }
        if (deadlineAt === null || Date.now() + waitMs < deadlineAt) {
          retryDelayMs = waitMs;
        }
      }

      if (retryDelayMs === null) {
        result = { res, text: res.status === 204 ? '' : await res.text() };
      } else {
        // Release the unread response before waiting to retry.
        attemptController.abort();
        result = { retryDelayMs };
      }
    } catch (err) {
      if (options.signal?.aborted) {
        throw err instanceof DOMException && err.name === 'AbortError'
          ? err
          : new DOMException('Aborted', 'AbortError');
      }
      if (tracked.abortedForTransition) {
        // Aborted because this tab left the identity the request was sent for.
        throw new AccountContextBlockedError();
      }

      const delayMs = canRetry && attempt < maxAttempts
        ? computeBackoffDelayMs(attempt, initialBackoffMs, backoffMultiplier, jitterMaxMs)
        : null;
      if (delayMs !== null && (deadlineAt === null || Date.now() + delayMs < deadlineAt)) {
        result = { retryDelayMs: delayMs };
      } else if (timedOut || isAbortError(err)) {
        throw new ApiError({
          status: 408,
          code: 'request_timeout',
          description: 'The request timed out before confirmation was received.',
        });
      } else {
        throw new ApiError({
          status: 0,
          code: 'network_error',
          description: 'Network connection interrupted. Check your internet connection and try again.',
        });
      }
    } finally {
      tracked.release();
      if (timeoutId !== null) window.clearTimeout(timeoutId);
      options.signal?.removeEventListener('abort', onCallerAbort);
    }

    if ('retryDelayMs' in result) {
      await sleepWithAbort(result.retryDelayMs, options.signal);
      attempt += 1;
      continue;
    }

    const { res, text } = result;
    if (identity.preBootstrap && !echoRetried) {
      // Sent before the first bootstrap: discard an answer given for another identity.
      if ((await confirmPreBootstrapResponse(res, identity)) === 'retry') {
        echoRetried = true;
        continue;
      }
    }

    if (res.ok) {
      // The offline check-in clock learns the server time from successful answers (A3).
      noteServerDate(res.headers.get('date'));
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
        const nextCsrf = (parsed as { csrf_token: string }).csrf_token;
        if (nextCsrf.startsWith('a.') && SESSION_PROMOTING_PATHS.has(cleanPath)) {
          advanceSessionCsrfEpoch(nextCsrf);
        } else {
          setCsrfToken(nextCsrf, requestEpoch);
        }
      }
      return parsed;
    }

    const requestId = res.headers.get('x-request-id');
    const headerRetryAfterSec = parseHttpRetryAfterSeconds(res.headers.get('retry-after'));
    const body = parseRawErrorBody(text);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || `Request failed (${res.status})`;
    const retryAfterSec = headerRetryAfterSec ?? extractBodyRetryAfterSeconds(body);

    // Bounded single CSRF recovery retry, and only for the identity the request was sent for:
    // a mutation is never re-sent after the browser changed account (MA-T3-09).
    if (res.status === 403 && code === 'csrf_invalid' && needsCsrf && !csrfRetried) {
      csrfRetried = true;
      if (await mayRetryAfterCsrfInvalid(identity.sentContext)) {
        continue;
      }
    }

    const isPreAuthLoginAttempt =
      cleanPath === '/api/v1/auth/login' ||
      cleanPath === '/api/v1/auth/login/mfa' ||
      cleanPath === '/api/v1/auth/passkeys/login/finish';

    if (isAccountContextMismatch(res.status, code)) {
      reportAccountContextMismatch(res.status, body);
      if (
        !needsCsrf &&
        !mismatchRetried &&
        (await shouldResendGetAfterMismatch(body, identity.sentContext))
      ) {
        mismatchRetried = true;
        continue;
      }
    } else if (
      res.status === 401 &&
      !options.skipAuthRedirect &&
      !isPreAuthLoginAttempt &&
      !isCredentialErrorCode(code)
    ) {
      clearCsrfToken();
      reportAccountContextMismatch(res.status, body);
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
      retryAfterSeconds: retryAfterSec,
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
  return parseHttpRetryAfterSeconds(header);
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

  const first = await uploadAvatarOnce(options, path);
  if (first.outcome.kind === 'forbidden' && first.outcome.error.code === 'csrf_invalid') {
    // Re-send only for the identity the upload was made for (MA-T3-09).
    if (await mayRetryAfterCsrfInvalid(first.sentContext)) {
      return (await uploadAvatarOnce(options, path)).outcome;
    }
  }
  return first.outcome;
}

async function uploadAvatarOnce(
  options: UploadAvatarOptions,
  path: string,
): Promise<{ outcome: AvatarUploadOutcome; sentContext: string | null }> {
  if (options.signal?.aborted) {
    return { outcome: { kind: 'aborted' }, sentContext: null };
  }

  let identity: AccountContextRequest;
  try {
    identity = await withAccountContext({}, { method: 'PUT' });
  } catch (err) {
    return {
      outcome: {
        kind: 'unauthorized',
        error: new ApiError({
          status: 409,
          code: 'account_context_mismatch',
          description: err instanceof Error ? err.message : 'This tab changed account.',
        }),
      },
      sentContext: null,
    };
  }
  const sentContext = identity.sentContext;

  let csrfToken: string;
  try {
    csrfToken = getCachedCsrfToken() ?? (await ensureCsrfToken(false, { signal: options.signal }));
  } catch (err) {
    if (options.signal?.aborted) return { outcome: { kind: 'aborted' }, sentContext };
    return {
      outcome: {
        kind: 'uncertain',
        error: new ApiError({
          status: 0,
          code: 'network_error',
          description:
            err instanceof Error
              ? err.message
              : 'Could not initialize security token before upload.',
        }),
      },
      sentContext,
    };
  }

  if (options.signal?.aborted) {
    return { outcome: { kind: 'aborted' }, sentContext };
  }

  const tracked = trackRequest('PUT', options.signal);
  let outcome: AvatarUploadOutcome;
  try {
    outcome = await sendAvatarXhr(options, path, identity.headers, csrfToken);
  } finally {
    tracked.release();
  }
  return { outcome, sentContext };
}

function sendAvatarXhr(
  options: UploadAvatarOptions,
  path: string,
  identityHeaders: Record<string, string>,
  csrfToken: string,
): Promise<AvatarUploadOutcome> {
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
    for (const [name, value] of Object.entries(identityHeaders)) {
      xhr.setRequestHeader(name, value);
    }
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
        if (!isCredentialErrorCode(code)) {
          clearCsrfToken();
          reportAccountContextMismatch(xhr.status, body);
        }
        finish({ kind: 'unauthorized', error: apiError });
        return;
      }

      if (isAccountContextMismatch(xhr.status, code)) {
        // Refused before the handler: nothing was uploaded. Never re-sent for another identity.
        reportAccountContextMismatch(xhr.status, body);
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

export function requestEmailOwnershipVerification(
  payload: StepUpCredentialPayload | string = {},
): Promise<MessageResponse> {
  const body = typeof payload === 'string' ? { current_password: payload } : payload;
  return apiFetch<MessageResponse>('/api/v1/me/email-ownership/requests', {
    method: 'POST',
    body,
    retryOnTransient: false,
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

export interface UploadMultipartOptions {
  path: string;
  method?: 'POST' | 'PUT';
  formData: FormData;
  headers?: Record<string, string>;
  payloadTooLargeCode?: string;
  networkErrorDescription?: string;
  signal?: AbortSignal;
}

export async function uploadMultipartFormData<T>(
  options: UploadMultipartOptions,
): Promise<T> {
  if (!isSafeSameOriginApiUrl(options.path)) {
    throw new ApiError({
      status: 400,
      code: 'invalid_request',
      description: 'The upload path is invalid.',
    });
  }

  let sentContext: string | null = null;
  try {
    return await uploadMultipartOnce<T>(options, (context) => {
      sentContext = context;
    });
  } catch (err) {
    if (
      err instanceof ApiError &&
      err.status === 403 &&
      err.code === 'csrf_invalid' &&
      (await mayRetryAfterCsrfInvalid(sentContext))
    ) {
      // Same identity: send the same upload once more with the fresh token (MA-T3-09).
      return uploadMultipartOnce<T>(options);
    }
    throw err;
  }
}

async function uploadMultipartOnce<T>(
  options: UploadMultipartOptions,
  onSent?: (sentContext: string | null) => void,
): Promise<T> {
  options.signal?.throwIfAborted();
  const identity = await withAccountContext(
    { Accept: 'application/json', ...options.headers },
    { method: options.method ?? 'POST' },
  );
  onSent?.(identity.sentContext);
  const headers: Record<string, string> = {
    ...identity.headers,
    'X-CSRF-Token':
      getCachedCsrfToken() ?? (await ensureCsrfToken(false, { signal: options.signal })),
  };

  const tracked = trackRequest(options.method ?? 'POST', options.signal);
  let res: Response;
  try {
    res = await fetch(options.path, {
      method: options.method ?? 'POST',
      credentials: 'include',
      headers,
      body: options.formData,
      signal: tracked.signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description:
        options.networkErrorDescription ??
        'Could not connect to the server while uploading the file. Try again.',
    });
  } finally {
    tracked.release();
  }

  if (res.ok) {
    return (await res.json()) as T;
  }

  const requestId = res.headers.get('x-request-id');
  const retryAfterSeconds = parseRetryAfterSeconds(res.headers.get('retry-after'));
  const body = await parseErrorBody(res);
  const code =
    res.status === 413
      ? (options.payloadTooLargeCode ?? 'payload_too_large')
      : body?.error || (res.status === 412 ? 'precondition_failed' : `http_${res.status}`);
  const description = body?.description || `Request failed (${res.status})`;

  if (isAccountContextMismatch(res.status, code)) {
    reportAccountContextMismatch(res.status, body);
  } else if (res.status === 401 && !isCredentialErrorCode(code)) {
    clearCsrfToken();
    reportAccountContextMismatch(res.status, body);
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

export function uploadEventBanner(
  options: UploadEventBannerOptions,
): Promise<AdminEventView> {
  const path = `/api/v1/admin/events/${encodeURIComponent(options.eventId)}/banner`;
  const formData = new FormData();
  formData.append('file', options.file);
  return uploadMultipartFormData<AdminEventView>({
    path,
    method: 'PUT',
    formData,
    headers: {
      'If-Match': `"banner-${options.bannerVersion}"`,
      'Upload-Attempt-ID': options.attemptId,
    },
    payloadTooLargeCode: 'event_banner_payload_too_large',
    networkErrorDescription:
      'Could not connect to the server while uploading the event cover. Try again.',
    signal: options.signal,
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
  const res = await fetchWithAccountContext(bannerUrl, { credentials: 'include', headers }, signal);
  if (!res.ok) {
    if (res.status === 401) {
      notifyUnauthorized();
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
  payloadOrPassword:
    | (StepUpCredentialPayload & { new_email: string })
    | string,
  legacyNewEmail?: string,
): Promise<EmailChangeRequestResponse> {
  const body =
    typeof payloadOrPassword === 'string'
      ? { current_password: payloadOrPassword, new_email: legacyNewEmail ?? '' }
      : payloadOrPassword;
  return apiFetch<EmailChangeRequestResponse>('/api/v1/me/email-change', {
    method: 'POST',
    skipAuthRedirect: true,
    body,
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
  payloadOrPassword:
    | (StepUpCredentialPayload & { reason?: string | null })
    | string,
  legacyReason?: string | null,
): Promise<MessageResponse> {
  const rawPayload =
    typeof payloadOrPassword === 'string'
      ? { current_password: payloadOrPassword, reason: legacyReason }
      : payloadOrPassword;
  const trimmedReason = rawPayload.reason?.trim() ?? '';
  const body: Record<string, unknown> = {
    ...(rawPayload.current_password != null ? { current_password: rawPayload.current_password } : {}),
    ...(rawPayload.step_up_token != null ? { step_up_token: rawPayload.step_up_token } : {}),
    ...(trimmedReason ? { reason: trimmedReason } : {}),
  };
  return apiFetch<MessageResponse>('/api/v1/me/deactivate', {
    method: 'POST',
    skipAuthRedirect: true,
    body,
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
    res = await fetchWithAccountContext(url, { credentials: 'include', headers }, options.signal);
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    if (err instanceof AccountContextBlockedError) {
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

    if (res.status === 401 && !isCredentialErrorCode(code)) {
      notifyUnauthorized();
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

export function approveAdminRegistration(
  registrationId: string,
  payload: ApproveRegistrationParams = {},
): Promise<AdminRegistrationView> {
  return apiFetch<AdminRegistrationView>(
    `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}/approve`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export function rejectAdminRegistration(
  registrationId: string,
  reviewNote: string,
  expectedStatus?: string,
): Promise<AdminRegistrationView> {
  return apiFetch<AdminRegistrationView>(
    `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}/reject`,
    {
      method: 'POST',
      body: {
        review_note: reviewNote,
        ...(expectedStatus ? { expected_status: expectedStatus } : {}),
      },
    },
  );
}

export function revokeAdminRegistration(
  registrationId: string,
  reviewNote: string,
  expectedStatus?: string,
): Promise<AdminRegistrationView> {
  return apiFetch<AdminRegistrationView>(
    `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}/revoke`,
    {
      method: 'POST',
      body: {
        review_note: reviewNote,
        ...(expectedStatus ? { expected_status: expectedStatus } : {}),
      },
    },
  );
}

export function rejectAdminSpeakerSubmission(
  submissionId: string,
  reviewNote: string,
): Promise<AdminSpeakerSubmissionView> {
  return apiFetch<AdminSpeakerSubmissionView>(
    `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}/reject`,
    {
      method: 'POST',
      body: { review_note: reviewNote },
    },
  );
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

export function liftEventParticipationRestriction(
  eventId: string,
  userId: string,
  reason: string,
): Promise<LiftRestrictionResponse> {
  return apiFetch<LiftRestrictionResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/restrictions/${encodeURIComponent(userId)}/lift`,
    {
      method: 'POST',
      body: { reason },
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

export function setupTotpMfa(
  payload: StepUpCredentialPayload | string = {},
): Promise<TotpSetupResponse> {
  const body = typeof payload === 'string' ? { current_password: payload } : payload;
  return apiFetch<TotpSetupResponse>('/api/v1/me/mfa/totp/setup', {
    method: 'POST',
    body,
  });
}

export function enableTotpMfa(code: string): Promise<TotpEnableResponse> {
  return apiFetch<TotpEnableResponse>('/api/v1/me/mfa/totp/enable', {
    method: 'POST',
    body: { code },
  });
}

export function disableTotpMfa(payload: {
  current_password?: string | null;
  step_up_token?: string | null;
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

export interface ListMyCertificatesParams {
  role_kind?: 'attendee' | 'speaker';
  event_id?: string;
  page?: number;
  page_size?: number;
}

export function listMyCertificates(
  params?: ListMyCertificatesParams,
  signal?: AbortSignal,
): Promise<ListResponse<CertificateOwnerView>> {
  return apiFetch<ListResponse<CertificateOwnerView>>('/api/v1/me/certificates', {
    method: 'GET',
    query: params
      ? {
          role_kind: params.role_kind,
          event_id: params.event_id,
          page: params.page,
          page_size: params.page_size,
        }
      : undefined,
    signal,
  });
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
  options?: { accountContext?: string },
): Promise<SyncCheckInsResponse> {
  return apiFetch<SyncCheckInsResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/sync`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
      expectAccountContext: options?.accountContext,
    },
  );
}

/**
 * `POST /api/v1/me/offline-check-ins/discards`: audits the owner's deliberate discard of the
 * check-ins one event left unsynced on this device (ADR-multi-account 3.10.5). Answers 204; the
 * device deletes the records only after it.
 */
export function discardOfflineCheckIns(
  eventId: string,
  count: number,
  options?: { accountContext?: string },
): Promise<void> {
  return apiFetch<void>('/api/v1/me/offline-check-ins/discards', {
    method: 'POST',
    body: { event_id: eventId, count },
    retryOnTransient: false,
    expectAccountContext: options?.accountContext,
  });
}

// ============================================================================
// Wave 5 Batch A: Multi-Device Sessions, Passkeys, & Data Export (F35, F38)
// ============================================================================

export function renewCurrentSession(): Promise<SessionRenewResponse> {
  return apiFetch<SessionRenewResponse>('/api/v1/auth/renew', {
    method: 'POST',
    skipAuthRedirect: true,
    retryOnTransient: false,
  });
}

export function listMySessions(signal?: AbortSignal): Promise<ActiveSessionsListResponse> {
  return apiFetch<ActiveSessionsListResponse>('/api/v1/me/sessions', {
    method: 'GET',
    signal,
  });
}

export function revokeMySession(sessionId: string): Promise<void> {
  return apiFetch<void>(`/api/v1/me/sessions/${encodeURIComponent(sessionId)}`, {
    method: 'DELETE',
    retryOnTransient: false,
  });
}

export function listMyPasskeys(signal?: AbortSignal): Promise<PasskeysListResponse> {
  return apiFetch<PasskeysListResponse>('/api/v1/me/passkeys', {
    method: 'GET',
    signal,
  });
}

export function beginPasskeyRegistration(
  payload: StepUpCredentialPayload = {},
): Promise<PasskeyRegistrationOptionsResponse> {
  return apiFetch<PasskeyRegistrationOptionsResponse>('/api/v1/me/passkeys/register/options', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function finishPasskeyRegistration(
  payload: FinishPasskeyRegistrationPayload,
): Promise<PasskeyView> {
  return apiFetch<PasskeyView>('/api/v1/me/passkeys/register/finish', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function renamePasskey(passkeyId: string, nickname: string): Promise<PasskeyView> {
  return apiFetch<PasskeyView>(`/api/v1/me/passkeys/${encodeURIComponent(passkeyId)}`, {
    method: 'PATCH',
    body: { nickname },
  });
}

export function deletePasskey(
  passkeyId: string,
  payload: StepUpCredentialPayload = {},
): Promise<void> {
  return apiFetch<void>(`/api/v1/me/passkeys/${encodeURIComponent(passkeyId)}`, {
    method: 'DELETE',
    body: payload,
    retryOnTransient: false,
  });
}

/**
 * Add Account and re-authentication of a member (ADR-multi-account 3.5.1). Only these sign-ins
 * send `intent` and `reauth_account_id`; a plain sign-in keeps today's request shape (3.9.7).
 */
export interface AddAccountRequestOptions {
  /** The member pid to re-authenticate (`reauth_account_id`). */
  reauthAccountId?: string | null;
  /** Sent from the transition overlay (see `ApiRequestOptions.accountOverlay`). */
  accountOverlay?: boolean;
}

/** The body fields of an add-mode sign-in; none for a plain sign-in. */
export function addAccountFields(
  add?: AddAccountRequestOptions | null,
): { intent?: 'add_account'; reauth_account_id?: string } {
  if (!add) return {};
  return add.reauthAccountId
    ? { intent: 'add_account', reauth_account_id: add.reauthAccountId }
    : { intent: 'add_account' };
}

/** Passkey options; a re-authentication sends `{ reauth_account_id }`, anything else no body. */
export function beginPasskeyLogin(
  add?: AddAccountRequestOptions | null,
): Promise<PasskeyAuthenticationOptionsResponse> {
  return apiFetch<PasskeyAuthenticationOptionsResponse>('/api/v1/auth/passkeys/login/options', {
    method: 'POST',
    ...(add?.reauthAccountId ? { body: { reauth_account_id: add.reauthAccountId } } : {}),
    skipAuthRedirect: true,
    retryOnTransient: false,
    accountOverlay: add?.accountOverlay,
  });
}

export function finishPasskeyLogin(
  payload: FinishPasskeyAuthenticationPayload,
  options?: { attemptId?: string; timeoutMs?: number; add?: AddAccountRequestOptions | null },
): Promise<LoginResponse> {
  const headers: Record<string, string> | undefined = options?.attemptId
    ? { 'X-Login-Attempt-Id': options.attemptId }
    : undefined;
  return apiFetch<LoginResponse>('/api/v1/auth/passkeys/login/finish', {
    method: 'POST',
    body: options?.add ? { ...payload, ...addAccountFields(options.add) } : payload,
    headers,
    timeoutMs: options?.timeoutMs ?? 30_000,
    skipAuthRedirect: true,
    retryOnTransient: false,
    accountOverlay: options?.add?.accountOverlay,
  });
}

export function exportMyPersonalData(
  payload: StepUpCredentialPayload | string = {},
): Promise<PersonalDataExportView> {
  const body = typeof payload === 'string' ? { current_password: payload } : payload;
  return apiFetch<PersonalDataExportView>('/api/v1/me/data-export', {
    method: 'POST',
    body,
    retryOnTransient: false,
  });
}

// ============================================================================
// Wave 5 Batch B: Co-Speakers, Series, Subscriptions, Feeds, Topic Bank
// ============================================================================

export function listSubmissionCoSpeakers(
  submissionId: string,
  signal?: AbortSignal,
): Promise<{ data: CoSpeakerInviteView[] }> {
  return apiFetch<{ data: CoSpeakerInviteView[] }>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/co-speakers`,
    { method: 'GET', signal },
  );
}

export function inviteSubmissionCoSpeaker(
  submissionId: string,
  payload: InviteCoSpeakerPayload,
): Promise<CoSpeakerInviteView> {
  return apiFetch<CoSpeakerInviteView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/co-speakers`,
    { method: 'POST', body: payload, retryOnTransient: false },
  );
}

export function revokeSubmissionCoSpeaker(submissionId: string, inviteId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/co-speakers/${encodeURIComponent(inviteId)}`,
    { method: 'DELETE', retryOnTransient: false },
  );
}

export function listMyCoSpeakerInvitations(
  signal?: AbortSignal,
): Promise<{ data: MyCoSpeakerInvitationView[] }> {
  return apiFetch<{ data: MyCoSpeakerInvitationView[] }>('/api/v1/me/co-speaker-invitations', {
    method: 'GET',
    signal,
  });
}

export function acceptCoSpeakerInvitation(
  invitationId: string,
  payload: AcceptCoSpeakerPayload = {},
): Promise<MyCoSpeakerInvitationView> {
  return apiFetch<MyCoSpeakerInvitationView>(
    `/api/v1/me/co-speaker-invitations/${encodeURIComponent(invitationId)}/accept`,
    { method: 'POST', body: payload, retryOnTransient: false },
  );
}

export function declineCoSpeakerInvitation(
  invitationId: string,
): Promise<MyCoSpeakerInvitationView> {
  return apiFetch<MyCoSpeakerInvitationView>(
    `/api/v1/me/co-speaker-invitations/${encodeURIComponent(invitationId)}/decline`,
    { method: 'POST', retryOnTransient: false },
  );
}

export function listPublicSeries(
  includeArchived = false,
  signal?: AbortSignal,
): Promise<EventSeriesListResponse> {
  return apiFetch<EventSeriesListResponse>('/api/v1/series', {
    method: 'GET',
    query: includeArchived ? { include_archived: true } : undefined,
    signal,
  });
}

export function getPublicSeries(
  idOrSlug: string,
  signal?: AbortSignal,
): Promise<EventSeriesDetailView> {
  return apiFetch<EventSeriesDetailView>(`/api/v1/series/${encodeURIComponent(idOrSlug)}`, {
    method: 'GET',
    signal,
  });
}

export function listAdminSeries(signal?: AbortSignal): Promise<EventSeriesListResponse> {
  return apiFetch<EventSeriesListResponse>('/api/v1/admin/series', {
    method: 'GET',
    signal,
  });
}

export function createAdminSeries(payload: CreateSeriesPayload): Promise<EventSeriesView> {
  return apiFetch<EventSeriesView>('/api/v1/admin/series', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function updateAdminSeries(
  seriesId: string,
  payload: UpdateSeriesPayload,
): Promise<EventSeriesView> {
  return apiFetch<EventSeriesView>(`/api/v1/admin/series/${encodeURIComponent(seriesId)}`, {
    method: 'PATCH',
    body: payload,
  });
}

export function listNotificationSubscriptions(signal?: AbortSignal): Promise<SubscriptionsResponse> {
  return apiFetch<SubscriptionsResponse>('/api/v1/me/notification-preferences/subscriptions', {
    method: 'GET',
    signal,
  });
}

export function upsertNotificationSubscription(
  payload: UpsertNotificationSubscriptionPayload,
): Promise<SubscriptionPreferenceView> {
  return apiFetch<SubscriptionPreferenceView>('/api/v1/me/notification-preferences/subscriptions', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function deleteNotificationSubscription(subscriptionId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/me/notification-preferences/subscriptions/${encodeURIComponent(subscriptionId)}`,
    { method: 'DELETE', retryOnTransient: false },
  );
}

export function getMyCalendarFeed(signal?: AbortSignal): Promise<MyCalendarFeedView> {
  return apiFetch<MyCalendarFeedView>('/api/v1/me/calendar-feed', {
    method: 'GET',
    signal,
  });
}

export function rotateMyCalendarFeed(): Promise<MyCalendarFeedView> {
  return apiFetch<MyCalendarFeedView>('/api/v1/me/calendar-feed/rotate', {
    method: 'POST',
    retryOnTransient: false,
  });
}

export function revokeMyCalendarFeed(): Promise<MyCalendarFeedView> {
  return apiFetch<MyCalendarFeedView>('/api/v1/me/calendar-feed', {
    method: 'DELETE',
    retryOnTransient: false,
  });
}

export interface UpdateMyCalendarFeedPreferencesPayload {
  include_volunteer_shifts?: boolean;
  reminder_minutes?: 15 | 30 | 60 | 1440 | null;
}

export function updateMyCalendarFeedPreferences(
  payload: UpdateMyCalendarFeedPreferencesPayload,
): Promise<MyCalendarFeedView> {
  return apiFetch<MyCalendarFeedView>('/api/v1/me/calendar-feed', {
    method: 'PATCH',
    body: payload,
    retryOnTransient: false,
  });
}

export function buildPublicCalendarFeedUrl(filters?: {
  series?: string;
  tag?: string;
  alarm?: number | null;
}): string {
  const origin = typeof window !== 'undefined' ? window.location.origin : '';
  const url = buildUrl('/api/v1/events/feed.ics', {
    series: filters?.series,
    tag: filters?.tag,
    alarm: filters?.alarm ?? undefined,
  });
  return origin ? `${origin}${url}` : url;
}

export function listTopicRequests(
  params?: {
    topic_id?: string;
    status?: TopicRequestStatus;
    tag?: string;
    q?: string;
    sort?: 'votes' | 'newest';
    page?: number;
    page_size?: number;
    signal?: AbortSignal;
  },
): Promise<ListResponse<TopicRequestView>> {
  return apiFetch<ListResponse<TopicRequestView>>('/api/v1/topic-bank', {
    method: 'GET',
    query: {
      topic_id: params?.topic_id,
      status: params?.status,
      tag: params?.tag,
      q: params?.q,
      sort: params?.sort && (params.sort === 'votes' ? 'top' : 'recent'),
      page: params?.page,
      page_size: params?.page_size,
    },
    signal: params?.signal,
  });
}

export function getTopicRequest(
  topicId: string,
  signal?: AbortSignal,
): Promise<TopicRequestView> {
  return apiFetch<TopicRequestView>(`/api/v1/topic-bank/${encodeURIComponent(topicId)}`, {
    method: 'GET',
    signal,
  });
}

export function listSimilarTopics(
  q: string,
  signal?: AbortSignal,
): Promise<SimilarTopicsResponse> {
  return apiFetch<SimilarTopicsResponse>('/api/v1/topic-bank/similar', {
    method: 'GET',
    query: { q },
    signal,
  });
}

export function createTopicRequest(payload: CreateTopicRequestPayload): Promise<TopicRequestView> {
  return apiFetch<TopicRequestView>('/api/v1/topic-bank', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function updateTopicRequest(
  topicId: string,
  payload: UpdateTopicRequestPayload,
): Promise<TopicRequestView> {
  return apiFetch<TopicRequestView>(`/api/v1/topic-bank/${encodeURIComponent(topicId)}`, {
    method: 'PATCH',
    body: payload,
  });
}

export function withdrawTopicRequest(topicId: string): Promise<TopicRequestView> {
  return apiFetch<TopicRequestView>(
    `/api/v1/topic-bank/${encodeURIComponent(topicId)}/withdraw`,
    { method: 'POST', retryOnTransient: false },
  );
}

export function toggleTopicRequestVote(topicId: string): Promise<TopicVoteResponseView> {
  return apiFetch<TopicVoteResponseView>(
    `/api/v1/topic-bank/${encodeURIComponent(topicId)}/vote`,
    { method: 'POST', retryOnTransient: false },
  );
}

export function upsertTopicSpeakerInterest(
  topicId: string,
  payload?: SpeakerInterestPayload,
): Promise<TopicSpeakerInterestMutationView> {
  return apiFetch<TopicSpeakerInterestMutationView>(
    `/api/v1/topic-bank/${encodeURIComponent(topicId)}/speaker-interest`,
    { method: 'POST', body: payload ?? {}, retryOnTransient: false },
  );
}

export function removeTopicSpeakerInterest(
  topicId: string,
): Promise<TopicSpeakerInterestMutationView> {
  return apiFetch<TopicSpeakerInterestMutationView>(
    `/api/v1/topic-bank/${encodeURIComponent(topicId)}/speaker-interest`,
    { method: 'DELETE', retryOnTransient: false },
  );
}

export function listAdminTopicRequests({
  signal,
  ...query
}: {
  status?: TopicRequestStatus;
  q?: string;
  sort: 'top' | 'recent';
  page: number;
  page_size: number;
  signal?: AbortSignal;
}): Promise<ListResponse<TopicRequestView>> {
  return apiFetch<ListResponse<TopicRequestView>>('/api/v1/admin/topic-bank', {
    method: 'GET',
    query,
    signal,
  });
}

export function moderateAdminTopicRequest(
  topicId: string,
  payload: ModerateTopicRequestPayload,
): Promise<TopicRequestView> {
  return apiFetch<TopicRequestView>(`/api/v1/admin/topic-bank/${encodeURIComponent(topicId)}`, {
    method: 'PATCH',
    body: payload,
  });
}

export function mergeAdminTopicRequest(
  sourceTopicId: string,
  payload: MergeTopicRequestPayload,
): Promise<MergeTopicResponseView> {
  return apiFetch<MergeTopicResponseView>(
    `/api/v1/admin/topic-bank/${encodeURIComponent(sourceTopicId)}/merge`,
    { method: 'POST', body: payload, retryOnTransient: false },
  );
}

export function listAdminTopicSpeakerInterests(
  topicId: string,
  signal?: AbortSignal,
): Promise<AdminTopicSpeakerInterestsResponse> {
  return apiFetch<AdminTopicSpeakerInterestsResponse>(
    `/api/v1/admin/topic-bank/${encodeURIComponent(topicId)}/speaker-interests`,
    { method: 'GET', signal },
  );
}

export function listAdminEventsSummary(
  signal?: AbortSignal,
): Promise<ListResponse<AdminEventSummaryView>> {
  return apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
    method: 'GET',
    query: { page: 1, page_size: 50, sort: '-starts_at' },
    signal,
  });
}

// ============================================================================
// Wave 5 Batch C: Q&A, Analytics, Badges, Reactions, Presence, Venue Maps, Recaps, UI Hints
// ============================================================================

export function listEventQuestions(
  eventId: string,
  params?: { session_id?: string; include_hidden?: boolean; signal?: AbortSignal },
): Promise<EventQuestionListResponse> {
  return apiFetch<EventQuestionListResponse>(
    `/api/v1/events/${encodeURIComponent(eventId)}/questions`,
    {
      method: 'GET',
      query: {
        session_id: params?.session_id,
        include_hidden: params?.include_hidden,
      },
      signal: params?.signal,
    },
  );
}

export function createEventQuestion(
  eventId: string,
  payload: CreateQuestionPayload,
): Promise<EventQuestionView> {
  return apiFetch<EventQuestionView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/questions`,
    { method: 'POST', body: payload, retryOnTransient: false },
  );
}

export function toggleEventQuestionUpvote(
  eventId: string,
  questionId: string,
): Promise<QuestionUpvoteResponseView> {
  return apiFetch<QuestionUpvoteResponseView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/questions/${encodeURIComponent(questionId)}/upvote`,
    { method: 'POST', retryOnTransient: false },
  );
}

export function moderateAdminEventQuestion(
  eventId: string,
  questionId: string,
  payload: ModerateQuestionPayload,
): Promise<EventQuestionView> {
  return apiFetch<EventQuestionView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/questions/${encodeURIComponent(questionId)}`,
    { method: 'PATCH', body: payload },
  );
}

export type ReportingGranularity = 'monthly' | 'quarterly' | 'yearly';
export type PublicImpactWindow = '6m' | '12m' | 'all';

export function getPublicCommunityImpact(
  params?: {
    window?: PublicImpactWindow;
    granularity?: ReportingGranularity;
    signal?: AbortSignal;
  },
): Promise<PublicCommunityImpactView> {
  return apiFetch<PublicCommunityImpactView>('/api/v1/community/impact', {
    method: 'GET',
    query: {
      window: params?.window,
      granularity: params?.granularity,
    },
    signal: params?.signal,
  });
}

export function getAdminAnalyticsOverview(
  params?: {
    months?: number;
    all_time?: boolean;
    granularity?: ReportingGranularity;
    series_id?: string;
    signal?: AbortSignal;
  },
): Promise<AdminAnalyticsOverviewView> {
  return apiFetch<AdminAnalyticsOverviewView>('/api/v1/admin/analytics/overview', {
    method: 'GET',
    query: {
      months: params?.months,
      all_time: params?.all_time,
      granularity: params?.granularity,
      series_id: params?.series_id,
    },
    signal: params?.signal,
  });
}

export function downloadAdminAnalyticsCsv(
  params?: {
    months?: number;
    all_time?: boolean;
    granularity?: ReportingGranularity;
    series_id?: string;
    signal?: AbortSignal;
  },
): Promise<void> {
  return downloadApiFile(
    '/api/v1/admin/analytics/overview.csv',
    'fcaj-analytics-overview.csv',
    {
      query: {
        months: params?.months,
        all_time: params?.all_time,
        granularity: params?.granularity,
        series_id: params?.series_id,
      },
      accept: 'text/csv, application/json',
      signal: params?.signal,
    },
  );
}

export function getAdminLiveEventAnalytics(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminLiveEventAnalyticsView> {
  return apiFetch<AdminLiveEventAnalyticsView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/live-analytics`,
    { method: 'GET', signal },
  );
}

export function getMyBadges(signal?: AbortSignal): Promise<MyBadgesResponse> {
  return apiFetch<MyBadgesResponse>('/api/v1/me/badges', {
    method: 'GET',
    signal,
  });
}

export function getEventReactions(
  eventId: string,
  windowMinutes = 60,
  signal?: AbortSignal,
): Promise<EventReactionsSummaryView> {
  return apiFetch<EventReactionsSummaryView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/reactions`,
    { method: 'GET', query: { window_minutes: windowMinutes }, signal },
  );
}

export function postEventReaction(
  eventId: string,
  reactionKind: ReactionKind,
): Promise<EventReactionsSummaryView> {
  return apiFetch<EventReactionsSummaryView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/reactions`,
    { method: 'POST', body: { reaction_kind: reactionKind }, retryOnTransient: false },
  );
}

export function getEventPresence(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventPresenceSummaryView> {
  return apiFetch<EventPresenceSummaryView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/presence`,
    { method: 'GET', signal },
  );
}

export function heartbeatEventPresence(
  eventId: string,
  payload: { surface?: PresenceSurface; is_typing?: boolean },
): Promise<EventPresenceSummaryView> {
  return apiFetch<EventPresenceSummaryView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/presence`,
    { method: 'POST', body: payload, retryOnTransient: false },
  );
}

export function getEventVenueMap(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventVenueMapView> {
  return apiFetch<EventVenueMapView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/venue-map`,
    { method: 'GET', signal },
  );
}

export function upsertAdminEventVenueMap(
  eventId: string,
  payload: UpsertVenueMapPayload,
): Promise<EventVenueMapView> {
  return apiFetch<EventVenueMapView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/venue-map`,
    { method: 'PUT', body: payload },
  );
}

export function deleteAdminEventVenueMap(eventId: string): Promise<void> {
  return apiFetch<void>(`/api/v1/admin/events/${encodeURIComponent(eventId)}/venue-map`, {
    method: 'DELETE',
    retryOnTransient: false,
  });
}

export function getMyEventRecap(
  eventId: string,
  signal?: AbortSignal,
): Promise<UserEventRecapView> {
  return apiFetch<UserEventRecapView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/me/recap`,
    { method: 'GET', signal },
  );
}

export function generateMyEventRecap(eventId: string): Promise<UserEventRecapView> {
  return apiFetch<UserEventRecapView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/me/recap`,
    { method: 'POST', retryOnTransient: false },
  );
}

export function listMyRecaps(
  params?: { page?: number; page_size?: number },
  signal?: AbortSignal,
): Promise<ListResponse<MyEventRecapSummaryView>> {
  return apiFetch<ListResponse<MyEventRecapSummaryView>>('/api/v1/me/recaps', {
    method: 'GET',
    query: params
      ? {
          page: params.page,
          page_size: params.page_size,
        }
      : undefined,
    signal,
  });
}

export function getMyUiHints(signal?: AbortSignal): Promise<UiHintsResponse> {
  return apiFetch<UiHintsResponse>('/api/v1/me/ui-hints', {
    method: 'GET',
    signal,
  });
}

export function dismissMyUiHint(key: string): Promise<UiHintsResponse> {
  return apiFetch<UiHintsResponse>(`/api/v1/me/ui-hints/${encodeURIComponent(key)}/dismiss`, {
    method: 'POST',
    retryOnTransient: false,
  });
}

export interface StepUpCredentialPayload {
  current_password?: string | null;
  step_up_token?: string | null;
}

export function startGoogleOAuth(
  payload?: {
    intent?: 'login' | 'register' | 'add_account';
    redirect_after?: string | null;
    /** Re-authentication of a member; only with `intent: 'add_account'`. */
    reauth_account_id?: string | null;
  },
  options?: { accountOverlay?: boolean },
): Promise<{ authorize_url: string }> {
  const body: Record<string, unknown> = { ...(payload ?? {}) };
  if (!body.reauth_account_id) delete body.reauth_account_id;
  return apiFetch<{ authorize_url: string }>('/api/v1/auth/oauth/google/start', {
    method: 'POST',
    body,
    skipAuthRedirect: true,
    retryOnTransient: false,
    accountOverlay: options?.accountOverlay,
  });
}

export function getMySecurityMethods(
  signal?: AbortSignal,
): Promise<import('../types/generated/SecurityMethodsView').SecurityMethodsView> {
  return apiFetch<import('../types/generated/SecurityMethodsView').SecurityMethodsView>(
    '/api/v1/me/security-methods',
    { method: 'GET', signal },
  );
}

export function getStepUpStatus(
  signal?: AbortSignal,
): Promise<import('../types/generated/StepUpStatusResponse').StepUpStatusResponse> {
  return apiFetch<import('../types/generated/StepUpStatusResponse').StepUpStatusResponse>(
    '/api/v1/me/step-up/status',
    { method: 'GET', signal },
  );
}

export function verifyPasswordStepUp(payload: {
  action: string;
  resource_scope?: string | null;
  current_password: string;
}): Promise<import('../types/generated/StepUpProofResponse').StepUpProofResponse> {
  return apiFetch<import('../types/generated/StepUpProofResponse').StepUpProofResponse>(
    '/api/v1/me/step-up/verify',
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function beginPasskeyStepUp(payload?: {
  action?: string | null;
  resource_scope?: string | null;
}): Promise<import('../types/generated/StepUpPasskeyOptionsResponse').StepUpPasskeyOptionsResponse> {
  return apiFetch<
    import('../types/generated/StepUpPasskeyOptionsResponse').StepUpPasskeyOptionsResponse
  >('/api/v1/me/step-up/passkey/options', {
    method: 'POST',
    body: payload ?? {},
    retryOnTransient: false,
  });
}

export function finishPasskeyStepUp(payload: {
  action: string;
  resource_scope?: string | null;
  challenge_id: string;
  credential: unknown;
}): Promise<import('../types/generated/StepUpProofResponse').StepUpProofResponse> {
  return apiFetch<import('../types/generated/StepUpProofResponse').StepUpProofResponse>(
    '/api/v1/me/step-up/passkey/finish',
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function startGoogleStepUp(payload: {
  action: string;
  resource_scope?: string | null;
  redirect_after?: string | null;
}): Promise<{ authorize_url: string }> {
  return apiFetch<{ authorize_url: string }>('/api/v1/me/step-up/google/start', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function startGoogleLink(
  payload?: StepUpCredentialPayload & { redirect_after?: string | null },
): Promise<{ authorize_url: string }> {
  return apiFetch<{ authorize_url: string }>('/api/v1/me/oauth/google/link/start', {
    method: 'POST',
    body: payload ?? {},
    retryOnTransient: false,
  });
}

export function unlinkGoogleOAuth(
  payload?: StepUpCredentialPayload,
): Promise<import('../types/api').LoginResponse> {
  return apiFetch<import('../types/api').LoginResponse>('/api/v1/me/oauth/google', {
    method: 'DELETE',
    body: payload ?? {},
    retryOnTransient: false,
  });
}

export function setInitialPassword(payload: {
  new_password: string;
  step_up_token?: string | null;
}): Promise<import('../types/api').LoginResponse> {
  return apiFetch<import('../types/api').LoginResponse>('/api/v1/me/password/set', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function removeLocalPassword(
  payload?: StepUpCredentialPayload,
): Promise<import('../types/api').LoginResponse> {
  return apiFetch<import('../types/api').LoginResponse>('/api/v1/me/password', {
    method: 'DELETE',
    body: payload ?? {},
    retryOnTransient: false,
  });
}

export async function cancelMfaLogin(): Promise<void> {
  await apiFetch<void>('/api/v1/auth/login/mfa/cancel', {
    method: 'POST',
    body: {},
    skipAuthRedirect: true,
    retryOnTransient: false,
  });
}

export function inspectRsvpReconfirmation(
  token: string,
  signal?: AbortSignal,
): Promise<RsvpReconfirmationInspectView> {
  return apiFetch<RsvpReconfirmationInspectView>('/api/v1/rsvp-reconfirmation/inspect', {
    method: 'POST',
    body: { token },
    skipAuthRedirect: true,
    retryOnTransient: false,
    signal,
  });
}

export function respondRsvpReconfirmation(
  token: string,
  action: RsvpReconfirmationAction,
): Promise<RsvpReconfirmationResponseView> {
  return apiFetch<RsvpReconfirmationResponseView>('/api/v1/rsvp-reconfirmation/respond', {
    method: 'POST',
    body: { token, action },
    skipAuthRedirect: true,
    retryOnTransient: false,
  });
}

export function respondMyRsvpReconfirmation(
  registrationId: string,
  action: RsvpReconfirmationAction,
): Promise<RsvpReconfirmationResponseView> {
  return apiFetch<RsvpReconfirmationResponseView>(
    `/api/v1/me/registrations/${encodeURIComponent(registrationId)}/reconfirm`,
    {
      method: 'POST',
      body: { action },
      retryOnTransient: false,
    },
  );
}

export function getMySpeakerFeedbackSummary(
  submissionId: string,
  signal?: AbortSignal,
): Promise<SpeakerOwnFeedbackSummaryView> {
  return apiFetch<SpeakerOwnFeedbackSummaryView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/feedback-summary`,
    { method: 'GET', signal },
  );
}

export function downloadSpeakerFeedbackDigestMarkdown(
  submissionId: string,
  signal?: AbortSignal,
): Promise<void> {
  const safeShort = submissionId.replace(/[^a-zA-Z0-9-]/g, '').slice(0, 8) || 'talk';
  return downloadApiFile(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/feedback-digest.md`,
    `feedback-digest-${safeShort}.md`,
    { accept: 'text/markdown, text/plain, */*', signal },
  );
}

export function downloadSpeakerFeedbackDigestPdf(
  submissionId: string,
  signal?: AbortSignal,
): Promise<void> {
  const safeShort = submissionId.replace(/[^a-zA-Z0-9-]/g, '').slice(0, 8) || 'talk';
  return downloadApiFile(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/feedback-digest.pdf`,
    `feedback-digest-${safeShort}.pdf`,
    { accept: 'application/pdf, */*', signal },
  );
}

// ============================================================================
// Phase 2 P2-F03: Pre-Event Lab / Setup Checklists
// ============================================================================

export function getEventLabChecklist(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventLabChecklistView> {
  return apiFetch<EventLabChecklistView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/lab-checklist`,
    { method: 'GET', signal },
  );
}

export function toggleEventLabChecklistProgress(
  eventId: string,
  itemId: string,
  completed: boolean,
): Promise<EventLabChecklistView> {
  return apiFetch<EventLabChecklistView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/lab-checklist/items/${encodeURIComponent(itemId)}/progress`,
    {
      method: 'PUT',
      body: { completed },
      retryOnTransient: false,
    },
  );
}

export function getAdminEventLabChecklist(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminEventLabChecklistView> {
  return apiFetch<AdminEventLabChecklistView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lab-checklist`,
    { method: 'GET', signal },
  );
}

export function replaceAdminEventLabChecklist(
  eventId: string,
  payload: ReplaceEventLabChecklistRequest,
): Promise<AdminEventLabChecklistView> {
  return apiFetch<AdminEventLabChecklistView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lab-checklist`,
    {
      method: 'PUT',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function applyAdminLabChecklistTemplate(
  eventId: string,
  payload: ApplyLabChecklistTemplateRequest,
): Promise<AdminEventLabChecklistView> {
  return apiFetch<AdminEventLabChecklistView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lab-checklist/apply-template`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function listAdminLabChecklistTemplates(
  signal?: AbortSignal,
): Promise<LabChecklistTemplateListResponse> {
  return apiFetch<LabChecklistTemplateListResponse>('/api/v1/admin/lab-checklist-templates', {
    method: 'GET',
    signal,
  });
}

export function createAdminLabChecklistTemplate(
  payload: CreateLabChecklistTemplateRequest,
): Promise<LabChecklistTemplateView> {
  return apiFetch<LabChecklistTemplateView>('/api/v1/admin/lab-checklist-templates', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function updateAdminLabChecklistTemplate(
  templateId: string,
  payload: UpdateLabChecklistTemplateRequest,
): Promise<LabChecklistTemplateView> {
  return apiFetch<LabChecklistTemplateView>(
    `/api/v1/admin/lab-checklist-templates/${encodeURIComponent(templateId)}`,
    {
      method: 'PUT',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function archiveAdminLabChecklistTemplate(
  templateId: string,
): Promise<LabChecklistTemplateView> {
  return apiFetch<LabChecklistTemplateView>(
    `/api/v1/admin/lab-checklist-templates/${encodeURIComponent(templateId)}/archive`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

// ============================================================================
// Phase 2 P2-F02: Attendee Networking Directory
// ============================================================================

export function getEventDirectory(
  eventId: string,
  params?: DirectoryQueryParams,
  signal?: AbortSignal,
): Promise<DirectoryListResponse> {
  const query: Record<string, string | number | undefined> = {
    q: params?.q?.trim() || undefined,
    role: params?.role && params.role !== 'all' ? params.role : undefined,
    experience: params?.experience && params.experience !== 'all' ? params.experience : undefined,
    occupation: params?.occupation && params.occupation !== 'all' ? params.occupation : undefined,
    tag: params?.tag?.trim() || undefined,
    page: params?.page,
    per_page: params?.per_page,
  };
  return apiFetch<DirectoryListResponse>(
    `/api/v1/events/${encodeURIComponent(eventId)}/directory`,
    { query, signal },
  );
}

export function getMyDirectoryConsent(
  eventId: string,
  signal?: AbortSignal,
): Promise<DirectoryConsentView> {
  return apiFetch<DirectoryConsentView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/directory/me`,
    { signal },
  );
}

export function upsertMyDirectoryConsent(
  eventId: string,
  payload: UpsertDirectoryConsentPayload,
): Promise<DirectoryConsentView> {
  return apiFetch<DirectoryConsentView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/directory/me`,
    {
      method: 'PUT',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function withdrawMyDirectoryConsent(
  eventId: string,
): Promise<DirectoryConsentView> {
  return apiFetch<DirectoryConsentView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/directory/me`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

export function getTagSuggestions(signal?: AbortSignal): Promise<TagSuggestionsResponse> {
  return apiFetch<TagSuggestionsResponse>('/api/v1/tags/suggestions', { signal });
}

export type ConditionalFetchResult<T> =
  | { notModified: true; etag: string | null }
  | { notModified: false; etag: string | null; data: T };

export async function conditionalApiFetch<T>(
  path: string,
  options: {
    etag?: string | null;
    query?: ApiRequestOptions['query'];
    signal?: AbortSignal;
    skipAuthRedirect?: boolean;
  } = {},
): Promise<ConditionalFetchResult<T>> {
  const url = buildUrl(path, options.query);
  if (!isSafeSameOriginApiUrl(url)) {
    throw new ApiError({
      status: 400,
      code: 'invalid_request',
      description: 'The API request path is invalid.',
    });
  }

  const headers: Record<string, string> = {
    Accept: 'application/json',
  };
  if (options.etag) {
    headers['If-None-Match'] = options.etag;
  }

  let res: Response;
  try {
    res = await fetchWithAccountContext(
      url,
      { credentials: 'include', cache: 'no-store', headers },
      options.signal,
    );
  } catch (err) {
    if (options.signal?.aborted || isAbortError(err) || err instanceof AccountContextBlockedError) {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description: 'Network connection interrupted. Check your internet connection and try again.',
    });
  }

  const responseEtag = res.headers.get('etag');
  if (res.status === 304) {
    return {
      notModified: true,
      etag: responseEtag ?? options.etag ?? null,
    };
  }

  if (res.ok) {
    const text = await res.text();
    const data = (text ? JSON.parse(text) : undefined) as T;
    return {
      notModified: false,
      etag: responseEtag,
      data,
    };
  }

  const requestId = res.headers.get('x-request-id');
  const retryAfterHeader = parseRetryAfterSeconds(res.headers.get('retry-after'));
  const body = await parseErrorBody(res);
  const retryAfterSeconds = retryAfterHeader ?? extractBodyRetryAfterSeconds(body);
  const code = body?.error || `http_${res.status}`;
  const description = body?.description || `Request failed (${res.status})`;
  if (res.status === 401 && !options.skipAuthRedirect) {
    notifyUnauthorized();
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

// ============================================================================
// Phase 2 P2-F05: Discovery & Referral Attribution
// ============================================================================

export function listAdminReferralCodes(params?: {
  event_id?: string;
  is_active?: boolean;
  partner_category?: string;
  signal?: AbortSignal;
}): Promise<ReferralCodeListResponse> {
  const qs = new URLSearchParams();
  if (params?.event_id) qs.set('event_id', params.event_id);
  if (typeof params?.is_active === 'boolean') qs.set('is_active', String(params.is_active));
  if (params?.partner_category) qs.set('partner_category', params.partner_category);
  const query = qs.toString();
  return apiFetch<ReferralCodeListResponse>(
    query ? `/api/v1/admin/referral-codes?${query}` : '/api/v1/admin/referral-codes',
    { signal: params?.signal },
  );
}

export function createAdminReferralCode(
  payload: CreateReferralCodePayload,
): Promise<ReferralCodeView> {
  return apiFetch<ReferralCodeView>('/api/v1/admin/referral-codes', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function updateAdminReferralCode(
  codeId: string,
  payload: UpdateReferralCodePayload,
): Promise<ReferralCodeView> {
  return apiFetch<ReferralCodeView>(`/api/v1/admin/referral-codes/${encodeURIComponent(codeId)}`, {
    method: 'PATCH',
    body: payload,
    retryOnTransient: false,
  });
}

export function getAdminEventAttribution(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventAttributionOverviewView> {
  return apiFetch<EventAttributionOverviewView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/attribution`,
    { signal },
  );
}

export function getEventRecommendations(
  params?: {
    limit?: number;
    exclude_full?: boolean;
  },
  signal?: AbortSignal,
): Promise<EventRecommendationsResponse> {
  const qs = new URLSearchParams();
  if (typeof params?.limit === 'number') qs.set('limit', String(params.limit));
  if (typeof params?.exclude_full === 'boolean') {
    qs.set('exclude_full', String(params.exclude_full));
  }
  const query = qs.toString();
  return apiFetch<EventRecommendationsResponse>(
    query ? `/api/v1/events/recommendations?${query}` : '/api/v1/events/recommendations',
    {
      method: 'GET',
      signal,
    },
  );
}
