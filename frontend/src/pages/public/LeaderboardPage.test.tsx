import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { boardView, entry } from '../../components/leaderboard/leaderboard.fixtures';
import { LEADERBOARD_LAST_URL_KEY } from '../../components/leaderboard/leaderboardUrlState';
import { resetCommunityFeaturesForTests } from '../../hooks/useCommunityFeatures';
import { ApiError } from '../../lib/api';
import type { LeaderboardQuery } from '../../lib/contributionsApi';
import type { LeaderboardView } from '../../types/api';
import { LeaderboardPage, SNAPSHOT_UPDATED_ANNOUNCEMENT } from './LeaderboardPage';

const { getLeaderboard, getConfig } = vi.hoisted(() => ({ getLeaderboard: vi.fn(), getConfig: vi.fn() }));
vi.mock('../../lib/contributionsApi', () => ({
  getLeaderboard: (...args: unknown[]) => getLeaderboard(...args),
  getContributionsConfig: (...args: unknown[]) => getConfig(...args),
}));

function renderBoard(path = '/leaderboard') {
  const router = createMemoryRouter(
    [
      { path: '/leaderboard', element: <LeaderboardPage /> },
      { path: '/members/:memberId/contributions', element: <p>Contribution page</p> },
    ],
    { initialEntries: [path] },
  );
  render(<RouterProvider router={router} />);
  return router;
}

function page2(overrides: Partial<LeaderboardView> = {}): LeaderboardView {
  return boardView({
    items: Array.from({ length: 6 }, (_, i) => entry(29 + i)),
    meta: { page: 2, page_size: 25, total_pages: 2, total_items: 31 },
    list_range: { first: 29, last: 34 },
    ...overrides,
  });
}

function calls(): LeaderboardQuery[] {
  return getLeaderboard.mock.calls.map((call) => call[0] as LeaderboardQuery);
}

const podiumNames = () =>
  within(document.querySelector('[data-slot="leaderboard-podium"]') as HTMLElement)
    .getAllByRole('heading', { level: 3 })
    .map((h) => h.textContent);

describe('LeaderboardPage', () => {
  beforeEach(() => {
    resetCommunityFeaturesForTests();
    getLeaderboard.mockReset();
    getConfig.mockReset();
    getConfig.mockResolvedValue({
      leaderboard_enabled: true,
      earliest_period: '2025-03',
      rules: [{ kind: 'event_attendance', label: 'Event attendance', points: 10, automatic: true }],
    });
    window.sessionStorage.clear();
  });

  afterEach(() => cleanup());

  it('keeps the first revision as as_of across page changes and drops it on Refresh', async () => {
    getLeaderboard.mockImplementation(async (query: LeaderboardQuery) =>
      query.page === 2 ? page2({ revision: query.asOf ?? 415, latest_revision: 415 }) : boardView(),
    );
    const router = renderBoard();

    expect(await screen.findByText('Showing ranks 4–28 of 34 ranked members')).toBeInTheDocument();
    expect(calls()[0]).toMatchObject({ period: 'all', page: 1, asOf: null });
    expect(screen.queryByText('The leaderboard has new results.')).not.toBeInTheDocument();

    fireEvent.click(screen.getAllByRole('button', { name: /Next/ })[0]);
    expect(await screen.findByText('Showing ranks 29–34 of 34 ranked members')).toBeInTheDocument();
    expect(calls()[1]).toMatchObject({ page: 2, asOf: 412 });
    expect(router.state.location.search).toBe('?page=2');
    expect(router.state.historyAction).toBe('PUSH');
    // The podium stays from the first response.
    expect(podiumNames()).toEqual(['Member 1', 'Member 2', 'Member 3']);

    // latest_revision 415 > kept 412: the notice shows even with realtime off.
    expect(await screen.findByText('The leaderboard has new results.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(calls()).toHaveLength(3));
    expect(calls()[2]).toMatchObject({ page: 2, asOf: null });
    await waitFor(() => expect(screen.queryByText('The leaderboard has new results.')).not.toBeInTheDocument());
  });

  it('drops as_of on a period change, which replaces the URL and resets the page', async () => {
    getLeaderboard.mockImplementation(async (query: LeaderboardQuery) =>
      query.page === 2 ? page2() : boardView(),
    );
    const router = renderBoard('/leaderboard?page=2');
    await screen.findByText('Showing ranks 29–34 of 34 ranked members');

    fireEvent.click(screen.getByRole('radio', { name: 'Year' }));
    await waitFor(() => expect(calls()).toHaveLength(2));
    expect(calls()[1]).toMatchObject({ period: 'year', page: 1, asOf: null });
    expect(router.state.historyAction).toBe('REPLACE');
    expect(router.state.location.search).toMatch(/^\?period=year&year=\d{4}$/);
    await waitFor(() =>
      expect(window.sessionStorage.getItem(LEADERBOARD_LAST_URL_KEY)).toBe(
        `/leaderboard${router.state.location.search}`,
      ),
    );
  });

  it('renders a snapshot_expired response whole, announces it and shows no notice', async () => {
    getLeaderboard.mockImplementation(async (query: LeaderboardQuery) =>
      query.page === 2
        ? page2({
            revision: 430,
            latest_revision: 430,
            snapshot_expired: true,
            podium: [entry(1, { member: { id: 'n-1', name: 'New Leader', avatar_url: null } }), entry(2), entry(3)],
          })
        : boardView(),
    );
    renderBoard();
    await screen.findByText('Showing ranks 4–28 of 34 ranked members');

    fireEvent.click(screen.getAllByRole('button', { name: /Next/ })[0]);
    await screen.findByText('Showing ranks 29–34 of 34 ranked members');

    expect(podiumNames()).toEqual(['New Leader', 'Member 2', 'Member 3']);
    const announcement = document.querySelector('[data-slot="leaderboard-announcement"]');
    expect(announcement).toHaveTextContent(SNAPSHOT_UPDATED_ANNOUNCEMENT);
    expect(announcement).toHaveAttribute('aria-live', 'polite');
    expect(screen.queryByText('The leaderboard has new results.')).not.toBeInTheDocument();
  });

  it('shows the empty state with Sign in for guests, and no placeholder podium', async () => {
    getLeaderboard.mockResolvedValue(boardView({ ranked_members: 0 }));
    renderBoard();
    expect(await screen.findByText('No one is on the leaderboard yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', expect.stringMatching(/^\/login/));
    expect(document.querySelector('[data-slot="leaderboard-podium"]')).toBeNull();
  });

  it('renders the not-found page when the switch is off (404)', async () => {
    getLeaderboard.mockRejectedValue(new ApiError({ status: 404, code: 'not_found', description: 'Not found' }));
    renderBoard();
    expect(await screen.findByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
  });

  it('shows an error with a retry', async () => {
    getLeaderboard
      .mockRejectedValueOnce(new ApiError({ status: 503, code: 'unavailable', description: 'Down' }))
      .mockResolvedValue(boardView());
    renderBoard();
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Showing ranks 4–28 of 34 ranked members')).toBeInTheDocument();
  });

  it('shows My Ranking with the reason for a member who is not eligible', async () => {
    getLeaderboard.mockResolvedValue(
      boardView({
        viewer: {
          eligible: false,
          reason: 'not_opted_in',
          rank: null,
          total_points: 30,
          events_contributed: 2,
          contributions_url: '/members/me-1/contributions',
        },
      }),
    );
    renderBoard();
    const panel = await screen.findByRole('region', { name: /My ranking/ });
    expect(within(panel).getByText('Not ranked')).toBeInTheDocument();
    expect(within(panel).getByText(/have not chosen to appear/)).toBeInTheDocument();
    expect(within(panel).getByRole('link', { name: 'View my contributions' })).toHaveAttribute(
      'href',
      '/members/me-1/contributions',
    );
  });
});
