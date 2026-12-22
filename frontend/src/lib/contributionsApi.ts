import { apiFetch, uploadMultipartFormData } from './api';
import type {
  AdminContributionAccessView,
  AdminContributionBulkAwardResultView,
  AdminContributionBulkCandidateView,
  AdminContributionBulkPreviewView,
  AdminContributionEntryView,
  AdminContributionEvidenceUploadView,
  AdminContributionMemberRowView,
  AdminContributionMemberSummaryView,
  AdminContributionNegativeBalanceView,
  AdminContributionOperationResultView,
  AdminContributionOperationView,
  AdminContributionQueueView,
  AdminContributionRescorePreviewView,
  AdminContributionRescoreResultView,
  AdminContributionRuleView,
  AdminContributionRunView,
  AdminContributionSourceView,
  AdminFeatureSwitchesView,
  ContributionHistoryView,
  ContributionsConfigView,
  ContributionSummaryView,
  LeaderboardView,
  ListResponse,
} from '../types/api';

export type LeaderboardPeriodKind = 'all' | 'year' | 'month';

export interface LeaderboardQuery {
  period: LeaderboardPeriodKind;
  year?: number | null;
  month?: number | null;
  page?: number;
  pageSize?: number;
  /** Revision of the first page; keeps ranks stable across page changes (ADR-056, 3.6). */
  asOf?: number | null;
}

/** Public config. Never 404; reports `leaderboard_enabled: false` when the switch is off. */
export function getContributionsConfig(options?: {
  signal?: AbortSignal;
}): Promise<ContributionsConfigView> {
  return apiFetch<ContributionsConfigView>('/api/v1/community/contributions/config', {
    signal: options?.signal,
    skipAuthRedirect: true,
    retryOnTransient: false,
  });
}

export function getLeaderboard(
  query: LeaderboardQuery,
  options?: { signal?: AbortSignal },
): Promise<LeaderboardView> {
  return apiFetch<LeaderboardView>('/api/v1/community/leaderboard', {
    query: {
      period: query.period,
      year: query.period === 'all' ? undefined : (query.year ?? undefined),
      month: query.period === 'month' ? (query.month ?? undefined) : undefined,
      page: query.page && query.page > 1 ? query.page : undefined,
      page_size: query.pageSize,
      as_of: query.asOf ?? undefined,
    },
    signal: options?.signal,
  });
}

export function getMemberContributions(
  memberId: string,
  params?: { months?: 12 | 24 },
  options?: { signal?: AbortSignal },
): Promise<ContributionSummaryView> {
  return apiFetch<ContributionSummaryView>(
    `/api/v1/members/${encodeURIComponent(memberId)}/contributions`,
    {
      query: { months: params?.months },
      signal: options?.signal,
    },
  );
}

export function getMemberContributionHistory(
  memberId: string,
  params?: { page?: number; pageSize?: number },
  options?: { signal?: AbortSignal },
): Promise<ContributionHistoryView> {
  return apiFetch<ContributionHistoryView>(
    `/api/v1/members/${encodeURIComponent(memberId)}/contributions/history`,
    {
      query: { page: params?.page, page_size: params?.pageSize },
      signal: options?.signal,
    },
  );
}

// ---------------------------------------------------------------------------------------------
// Admin (ADR-056, design 4.7, 4.13 Admin page, 4.15). Every route answers `Cache-Control: no-store`.
// Writes carry an idempotency key that the dialog creates when it opens and reuses on retries. The
// step-up proof travels in the HttpOnly step-up cookie that `POST /api/v1/me/step-up/verify` sets;
// the backend reads it when no `X-Step-Up-Token` header is sent.
// ---------------------------------------------------------------------------------------------

const ADMIN_BASE = '/api/v1/admin/contributions';

/** A list without paging (`{ data }`). */
export interface DataList<T> {
  data: T[];
}

/** Evidence attached to a write: an uploaded file (`evidence_id`) or a public HTTPS link. */
export type ContributionEvidenceInput = { evidence_id: string } | { url: string };

export interface ContributionEntryBody {
  entry_type: 'award' | 'adjustment';
  kind: string;
  points?: number | null;
  contributed_at: string;
  event_id?: string | null;
  public_description?: string | null;
  internal_reason: string;
  idempotency_key: string;
  evidence?: ContributionEvidenceInput[];
}

export interface ContributionReasonBody {
  internal_reason: string;
  idempotency_key: string;
  evidence?: ContributionEvidenceInput[];
}

export interface ContributionCreditSourceBody extends ContributionReasonBody {
  source_type: string;
  source_id: string;
}

export interface ContributionBulkBody {
  kind: string;
  points?: number | null;
  member_ids: string[];
  public_description?: string | null;
  preview_hash?: string;
  internal_reason?: string;
  idempotency_key?: string;
  evidence?: ContributionEvidenceInput[];
}

export interface ContributionRuleBody {
  kind: string;
  points?: number | null;
  enabled?: boolean;
  effective_from: string;
  internal_reason: string;
  idempotency_key: string;
}

export interface ContributionRescoreBody {
  kind: string;
  effective_from: string;
  points?: number | null;
  enabled?: boolean;
  preview_hash?: string;
  internal_reason?: string;
  idempotency_key?: string;
}

interface PageArgs {
  page?: number;
  pageSize?: number;
}

function adminGet<T>(
  path: string,
  query?: Record<string, string | number | undefined | null>,
  signal?: AbortSignal,
): Promise<T> {
  return apiFetch<T>(`${ADMIN_BASE}${path}`, { query, signal });
}

function adminPost<T>(path: string, body: unknown): Promise<T> {
  return apiFetch<T>(`${ADMIN_BASE}${path}`, { method: 'POST', body });
}

const id = encodeURIComponent;

export function getContributionAccess(options?: {
  signal?: AbortSignal;
}): Promise<AdminContributionAccessView> {
  return adminGet('/access', undefined, options?.signal);
}

export function searchContributionMembers(
  params: { q?: string } & PageArgs,
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionMemberRowView>> {
  return adminGet(
    '/members',
    { q: params.q || undefined, page: params.page, page_size: params.pageSize },
    signal,
  );
}

export function getContributionMember(
  memberId: string,
  signal?: AbortSignal,
): Promise<AdminContributionMemberSummaryView> {
  return adminGet(`/members/${id(memberId)}`, undefined, signal);
}

export function getContributionMemberEntries(
  memberId: string,
  params: PageArgs = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionEntryView>> {
  return adminGet(
    `/members/${id(memberId)}/entries`,
    { page: params.page, page_size: params.pageSize },
    signal,
  );
}

export function getContributionMemberSources(
  memberId: string,
  params: { eventId?: string | null } = {},
  signal?: AbortSignal,
): Promise<DataList<AdminContributionSourceView>> {
  return adminGet(
    `/members/${id(memberId)}/sources`,
    { event_id: params.eventId || undefined },
    signal,
  );
}

export function recordContributionEntry(
  memberId: string,
  body: ContributionEntryBody,
): Promise<AdminContributionOperationResultView> {
  return adminPost(`/members/${id(memberId)}/entries`, body);
}

export function creditContributionSource(
  memberId: string,
  body: ContributionCreditSourceBody,
): Promise<AdminContributionOperationResultView> {
  return adminPost(`/members/${id(memberId)}/credit-source`, body);
}

export function reverseContributionEntry(
  entryId: string,
  body: ContributionReasonBody,
): Promise<AdminContributionOperationResultView> {
  return adminPost(`/entries/${id(entryId)}/reverse`, body);
}

export function replaceContributionEntry(
  entryId: string,
  body: ContributionEntryBody,
): Promise<AdminContributionOperationResultView> {
  return adminPost(`/entries/${id(entryId)}/replace`, body);
}

export function getBulkCandidates(
  eventId: string,
  params: { role?: string; q?: string } & PageArgs = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionBulkCandidateView>> {
  return adminGet(
    `/events/${id(eventId)}/bulk-candidates`,
    {
      role: params.role || undefined,
      q: params.q || undefined,
      page: params.page,
      page_size: params.pageSize,
    },
    signal,
  );
}

export function previewBulkAward(
  eventId: string,
  body: ContributionBulkBody,
): Promise<AdminContributionBulkPreviewView> {
  return adminPost(`/events/${id(eventId)}/bulk-preview`, body);
}

export function applyBulkAward(
  eventId: string,
  body: ContributionBulkBody,
): Promise<AdminContributionBulkAwardResultView> {
  return adminPost(`/events/${id(eventId)}/bulk-award`, body);
}

export function getNegativeBalances(
  params: PageArgs = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionNegativeBalanceView>> {
  return adminGet('/negative-balances', { page: params.page, page_size: params.pageSize }, signal);
}

export function getContributionOperations(
  params: { type?: string; memberId?: string; actorId?: string } & PageArgs = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionOperationView>> {
  return adminGet(
    '/operations',
    {
      type: params.type || undefined,
      member_id: params.memberId || undefined,
      actor_id: params.actorId || undefined,
      page: params.page,
      page_size: params.pageSize,
    },
    signal,
  );
}

export function getContributionRuns(
  params: PageArgs = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminContributionRunView>> {
  return adminGet('/runs', { page: params.page, page_size: params.pageSize }, signal);
}

export function getContributionQueue(signal?: AbortSignal): Promise<AdminContributionQueueView> {
  return adminGet('/queue', undefined, signal);
}

export function getContributionRules(
  signal?: AbortSignal,
): Promise<DataList<AdminContributionRuleView>> {
  return adminGet('/rules', undefined, signal);
}

export function createContributionRuleVersion(
  body: ContributionRuleBody,
): Promise<AdminContributionOperationResultView> {
  return adminPost('/rules', body);
}

export function previewRescore(
  body: ContributionRescoreBody,
): Promise<AdminContributionRescorePreviewView> {
  return adminPost('/rescore/preview', body);
}

export function applyRescore(
  body: ContributionRescoreBody,
): Promise<AdminContributionRescoreResultView> {
  return adminPost('/rescore', body);
}

/** Evidence limits, checked before the upload (design 5.2). */
export const EVIDENCE_MAX_BYTES = 10 * 1024 * 1024;
export const EVIDENCE_ACCEPTED_TYPES = [
  'application/pdf',
  'image/png',
  'image/jpeg',
  'image/webp',
] as const;
export const EVIDENCE_TOO_LARGE_CODE = 'contribution_evidence_payload_too_large';

/**
 * `POST /evidence`: one multipart part `file`. Every 413, including nginx's own HTML 413, maps to
 * `contribution_evidence_payload_too_large`.
 */
export function uploadContributionEvidence(
  file: File,
  signal?: AbortSignal,
): Promise<AdminContributionEvidenceUploadView> {
  const formData = new FormData();
  formData.append('file', file);
  return uploadMultipartFormData<AdminContributionEvidenceUploadView>({
    path: `${ADMIN_BASE}/evidence`,
    formData,
    payloadTooLargeCode: EVIDENCE_TOO_LARGE_CODE,
    networkErrorDescription: 'Could not connect to the server while uploading the evidence. Try again.',
    signal,
  });
}

export function contributionEvidenceDownloadUrl(evidenceId: string): string {
  return `${ADMIN_BASE}/evidence/${id(evidenceId)}`;
}

// Runtime feature switches (`/admin/settings`, design 4.15).

export type FeatureSwitchKey = 'community_leaderboard_enabled' | 'ink_theme_enabled';

export function getAdminFeatureSwitches(options?: {
  signal?: AbortSignal;
}): Promise<AdminFeatureSwitchesView> {
  return apiFetch<AdminFeatureSwitchesView>('/api/v1/admin/settings/feature-switches', {
    signal: options?.signal,
  });
}

export function patchAdminFeatureSwitch(
  key: FeatureSwitchKey | string,
  enabled: boolean,
): Promise<AdminFeatureSwitchesView> {
  return apiFetch<AdminFeatureSwitchesView>('/api/v1/admin/settings/feature-switches', {
    method: 'PATCH',
    body: { switch: key, enabled },
  });
}