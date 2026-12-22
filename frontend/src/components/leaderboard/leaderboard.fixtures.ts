import type { LeaderboardEntryView, LeaderboardView } from '../../types/api';

/** Test fixtures shared by the leaderboard Vitest suites. */
export function entry(rank: number, overrides: Partial<LeaderboardEntryView> = {}): LeaderboardEntryView {
  return {
    rank,
    member: {
      id: `00000000-0000-4000-8000-${String(rank).padStart(12, '0')}`,
      name: `Member ${rank}`,
      avatar_url: null,
    },
    total_points: 200 - rank,
    events_contributed: 3,
    is_viewer: false,
    ...overrides,
  };
}

export function boardView(overrides: Partial<LeaderboardView> = {}): LeaderboardView {
  const ranked = overrides.ranked_members ?? 34;
  const podiumCount = Math.min(3, ranked);
  return {
    period: { kind: 'all', year: null, month: null, label: 'All time' },
    revision: 412,
    latest_revision: 412,
    snapshot_expired: false,
    updated_at: '2026-12-20T09:41:07+07:00',
    podium: Array.from({ length: podiumCount }, (_, i) => entry(i + 1)),
    items: ranked > 3 ? Array.from({ length: Math.min(25, ranked - 3) }, (_, i) => entry(i + 4)) : [],
    meta: {
      page: 1,
      page_size: 25,
      total_pages: Math.max(1, Math.ceil(Math.max(0, ranked - 3) / 25)),
      total_items: Math.max(0, ranked - 3),
    },
    ranked_members: ranked,
    list_range: ranked > 3 ? { first: 4, last: Math.min(28, ranked) } : null,
    viewer: null,
    ...overrides,
  };
}
