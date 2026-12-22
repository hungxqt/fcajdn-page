import { apiFetch } from './api';
import type {
  ContributionHistoryView,
  ContributionsConfigView,
  ContributionSummaryView,
  LeaderboardView,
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
