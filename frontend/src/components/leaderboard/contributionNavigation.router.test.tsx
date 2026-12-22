import { Suspense } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, screen } from '@testing-library/react';
import { createMemoryRouter, Outlet, RouterProvider, useNavigate } from 'react-router-dom';
import {
  MemberContributionsPage,
  navigateToContributions,
  preloadContributionPage,
} from './contributionNavigation';

// The page's requests stay pending, so it renders its loading skeleton.
vi.mock('../../lib/membersApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib/membersApi')>()),
  getPublicMemberProfile: () => new Promise(() => undefined),
}));
vi.mock('../../lib/contributionsApi', () => ({
  getMemberContributions: () => new Promise(() => undefined),
  getMemberContributionHistory: () => new Promise(() => undefined),
}));

const HREF = '/members/m-1/contributions';

function Board() {
  const navigate = useNavigate();
  return (
    <div>
      <h1>Board</h1>
      <button type="button" onClick={() => void navigateToContributions(navigate, HREF, 'Minh Builder')}>
        Open
      </button>
    </div>
  );
}

describe('R3-1: the view transition captures the contribution page, not the board or the fallback', () => {
  afterEach(() => {
    cleanup();
    Reflect.deleteProperty(document, 'startViewTransition');
  });

  it('has the contribution page skeleton in the DOM when the transition callback returns', async () => {
    let atCallbackReturn: { skeleton: boolean; board: boolean; fallback: boolean } | null = null;
    Object.defineProperty(document, 'startViewTransition', {
      configurable: true,
      writable: true,
      value: (cb: () => void) => {
        cb();
        atCallbackReturn = {
          skeleton: document.querySelector('[data-slot="contribution-page-skeleton"]') !== null,
          board: screen.queryByRole('heading', { name: 'Board' }) !== null,
          fallback: screen.queryByText('Loading page…') !== null,
        };
        return { finished: Promise.resolve(), ready: Promise.resolve(), updateCallbackDone: Promise.resolve() };
      },
    });

    const router = createMemoryRouter(
      [
        {
          element: (
            <Suspense fallback={<p>Loading page…</p>}>
              <Outlet />
            </Suspense>
          ),
          children: [
            { path: '/leaderboard', element: <Board /> },
            { path: '/members/:memberId/contributions', element: <MemberContributionsPage /> },
          ],
        },
      ],
      { initialEntries: ['/leaderboard'] },
    );
    render(<RouterProvider router={router} />);
    await preloadContributionPage();

    await act(async () => {
      screen.getByRole('button', { name: 'Open' }).click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(atCallbackReturn).toEqual({ skeleton: true, board: false, fallback: false });
    expect(router.state.location.pathname).toBe(HREF);
    expect(router.state.location.state).toEqual({ memberName: 'Minh Builder', focusHeading: true });
    // The skeleton shows the member name from route state as plain text, not as a heading.
    expect(screen.getByText('Minh Builder').tagName).toBe('P');
    expect(document.documentElement).not.toHaveAttribute('data-page-transition');
  });
});
