import { apiFetch, conditionalApiFetch, type ConditionalFetchResult } from './api';
import type {
  AdminEventPollView,
  AdminEventPollsOverviewView,
  CastPollVoteParams,
  CastPollVoteResponseView,
  CreateEventPollParams,
  EventPollsListView,
  ListResponse,
  PollVotersListView,
  PublicProgramItemView,
  UpdateEventPollParams,
} from '../types/generated';

export type { ConditionalFetchResult };

export function fetchPublicEventPolls(
  eventId: string,
  options: { etag?: string | null; signal?: AbortSignal } = {},
): Promise<ConditionalFetchResult<EventPollsListView>> {
  return conditionalApiFetch<EventPollsListView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/polls`,
    { etag: options.etag, signal: options.signal },
  );
}

export function castPollVote(
  eventId: string,
  pollId: string,
  payload: CastPollVoteParams,
): Promise<CastPollVoteResponseView> {
  return apiFetch<CastPollVoteResponseView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/vote`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function fetchAdminEventPolls(
  eventId: string,
  options: { etag?: string | null; signal?: AbortSignal } = {},
): Promise<ConditionalFetchResult<AdminEventPollsOverviewView>> {
  return conditionalApiFetch<AdminEventPollsOverviewView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls`,
    { etag: options.etag, signal: options.signal },
  );
}

export function createAdminEventPoll(
  eventId: string,
  payload: CreateEventPollParams,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function updateAdminEventPoll(
  eventId: string,
  pollId: string,
  payload: UpdateEventPollParams,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function openAdminEventPoll(
  eventId: string,
  pollId: string,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/open`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

export function closeAdminEventPoll(
  eventId: string,
  pollId: string,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/close`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

export function revealAdminQuizPoll(
  eventId: string,
  pollId: string,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/reveal`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

export function archiveAdminEventPoll(
  eventId: string,
  pollId: string,
): Promise<AdminEventPollView> {
  return apiFetch<AdminEventPollView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/archive`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

export function listAdminPollVoters(
  eventId: string,
  pollId: string,
  options: { page?: number; per_page?: number; signal?: AbortSignal } = {},
): Promise<PollVotersListView> {
  return apiFetch<PollVotersListView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/polls/${encodeURIComponent(pollId)}/voters`,
    {
      query: {
        page: options.page ?? 1,
        per_page: options.per_page ?? 50,
      },
      signal: options.signal,
    },
  );
}

export function listApprovedEventSessions(
  eventId: string,
  signal?: AbortSignal,
): Promise<ListResponse<PublicProgramItemView>> {
  return apiFetch<ListResponse<PublicProgramItemView>>(
    `/api/v1/events/${encodeURIComponent(eventId)}/program`,
    {
      query: { page: 1, page_size: 50 },
      signal,
    },
  );
}
