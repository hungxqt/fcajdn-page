import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { memberProfile } from '../../components/members/memberProfile.fixtures';
import { LEADERBOARD_LAST_URL_KEY } from '../../components/leaderboard/leaderboardUrlState';
import { ApiError } from '../../lib/api';
import type { ContributionSummaryView } from '../../types/api';
import { MemberContributionsPage } from './MemberContributionsPage';

const { getProfile, getSummary, getHistory } = vi.hoisted(() => ({
  getProfile: vi.fn(),
  getSummary: vi.fn(),
  getHistory: vi.fn(),
}));
vi.mock('../../lib/membersApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib/membersApi')>()),
  getPublicMemberProfile: (...args: unknown[]) => getProfile(...args),
}));
vi.mock('../../lib/contributionsApi', () => ({
  getMemberContributions: (...args: unknown[]) => getSummary(...args),
  getMemberContributionHistory: (...args: unknown[]) => getHistory(...args),
}));

const MEMBER_ID = '22222222-2222-4222-8222-222222222222';
const PATH = `/members/${MEMBER_ID}/contributions`;

function summary(overrides: Partial<ContributionSummaryView> = {}): ContributionSummaryView {
  return {
    member: { id: MEMBER_ID, name: 'Minh Builder', avatar_url: null },
    is_owner: false,
    publicly_listed: true,
    revision: 412,
    updated_at: '2026-12-20T09:41:07+07:00',
    total_points: 140,
    all_time_rank: 1,
    ranked_members: 34,
    honor_rank: 1,
    events_contributed: 5,
    latest_badge: { name: 'Featured Speaker', icon_key: 'mic' },
    breakdown: [
      { kind: 'speaker_talk', label: 'Main speaker talk', points: 100, entries: 2, share_percent: 71.4 },
      { kind: 'event_attendance', label: 'Event attendance', points: 40, entries: 4, share_percent: 28.6 },
    ],
    adjustments: { points: -10, entries: 1 },
    trend: [{ month: '2026-12', points: 60, events: 2 }],
    ...overrides,
  };
}

function renderPage(state: unknown = { memberName: 'Minh Builder', focusHeading: true }) {
  const router = createMemoryRouter(
    [{ path: '/members/:memberId/contributions', element: <MemberContributionsPage /> }],
    { initialEntries: [{ pathname: PATH, state }] },
  );
  render(<RouterProvider router={router} />);
  return router;
}

describe('MemberContributionsPage', () => {
  beforeEach(() => {
    getProfile.mockReset().mockResolvedValue(memberProfile({ id: MEMBER_ID }));
    getSummary.mockReset().mockResolvedValue(summary());
    getHistory.mockReset().mockResolvedValue({
      items: [],
      meta: { page: 1, page_size: 20, total_pages: 1, total_items: 0 },
    });
    window.sessionStorage.clear();
  });

  afterEach(() => cleanup());

  it('fetches profile and summary in parallel and renders the compact header, rank line and sections', async () => {
    window.sessionStorage.setItem(LEADERBOARD_LAST_URL_KEY, '/leaderboard?period=year&year=2026&page=2');
    renderPage();

    const heading = await screen.findByRole('heading', { level: 1, name: 'Minh Builder' });
    expect(getProfile).toHaveBeenCalledWith(MEMBER_ID, expect.anything());
    expect(getSummary).toHaveBeenCalledWith(MEMBER_ID, { months: 12 }, expect.anything());
    expect(heading).toHaveAttribute('data-page-heading');
    expect(screen.getByRole('heading', { level: 2, name: 'Contributions' })).toBeInTheDocument();
    // Compact: no About block.
    expect(screen.queryByRole('heading', { name: 'About' })).not.toBeInTheDocument();
    const rankLine = document.querySelector('[data-slot="contribution-rank-line"]') as HTMLElement;
    expect(rankLine).toHaveTextContent('All-time rank 1 of 34');
    expect(within(rankLine).getByText('1')).toHaveClass('lb-honor-text--1');
    expect(document.querySelector('.member-avatar')).toHaveClass('member-avatar--xl', 'member-avatar--honor-1');
    expect(screen.getByText('Featured Speaker')).toBeInTheDocument();
    expect(screen.getByText('-10 points')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Back to leaderboard/ })).toHaveAttribute(
      'href',
      '/leaderboard?period=year&year=2026&page=2',
    );
  });

  it('focuses the h1 once per location.key when state.focusHeading is set', async () => {
    const router = renderPage();
    const heading = await screen.findByRole('heading', { level: 1, name: 'Minh Builder' });
    await waitFor(() => expect(document.activeElement).toBe(heading));

    // A later update for the same location does not move focus again.
    heading.blur();
    expect(document.activeElement).toBe(document.body);
    fireEvent.click(screen.getByRole('radio', { name: '24 months' }));
    await waitFor(() => expect(getSummary).toHaveBeenCalledWith(MEMBER_ID, { months: 24 }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(document.activeElement).toBe(document.body);

    // A new navigation (new key) focuses again.
    await act(async () => {
      await router.navigate(`${PATH}?history_page=2`, { state: { memberName: 'Minh Builder', focusHeading: true } });
    });
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1, name: 'Minh Builder' })),
    );
  });

  it('leaves focus alone without state.focusHeading', async () => {
    renderPage(null);
    await screen.findByRole('heading', { level: 1, name: 'Minh Builder' });
    await act(async () => {
      await Promise.resolve();
    });
    expect(document.activeElement).toBe(document.body);
  });

  it('renders not found, with a focused h1, when the contributions summary is 404', async () => {
    getSummary.mockRejectedValue(new ApiError({ status: 404, code: 'not_found', description: 'Not found' }));
    renderPage();
    const heading = await screen.findByRole('heading', { level: 1, name: 'Page not found' });
    await waitFor(() => expect(document.activeElement).toBe(heading));
  });

  it('renders not found when the profile is 404', async () => {
    getProfile.mockRejectedValue(new ApiError({ status: 404, code: 'not_found', description: 'Not found' }));
    renderPage();
    expect(await screen.findByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
  });

  it('tells the owner why they are not on the public leaderboard', async () => {
    getProfile.mockResolvedValue(memberProfile({ id: MEMBER_ID, is_owner: true }));
    getSummary.mockResolvedValue(
      summary({ is_owner: true, publicly_listed: false, all_time_rank: null, ranked_members: null, honor_rank: null }),
    );
    renderPage();
    await screen.findByRole('heading', { level: 1, name: 'Minh Builder' });
    const rankLine = document.querySelector('[data-slot="contribution-rank-line"]') as HTMLElement;
    expect(rankLine).toHaveTextContent(
      'Not on the public leaderboard: you have not chosen to appear on the leaderboard.',
    );
    expect(within(rankLine).getByRole('link', { name: 'Profile settings' })).toBeInTheDocument();
    expect(document.querySelector('.member-avatar')).not.toHaveClass('member-avatar--honor');
  });

  it('shows the member name from route state as plain text while loading', () => {
    getProfile.mockReturnValue(new Promise(() => undefined));
    renderPage();
    const skeleton = document.querySelector('[data-slot="contribution-page-skeleton"]') as HTMLElement;
    expect(skeleton).toBeInTheDocument();
    expect(within(skeleton).getByText('Minh Builder').tagName).toBe('P');
    expect(within(skeleton).queryByRole('heading', { level: 1 })).toBeNull();
  });
});
