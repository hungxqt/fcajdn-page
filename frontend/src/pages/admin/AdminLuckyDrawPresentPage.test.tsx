import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminLuckyDrawPresentPage } from './AdminLuckyDrawPresentPage';
import * as authContext from '../../context/AuthContext';
import * as luckyDrawApi from '../../lib/luckyDrawApi';
import * as offlineStore from '../../lib/offlineCheckInStore';
import type { LuckyDrawOverviewView, LuckyDrawPrizeView, LuckyDrawWinnerView } from '../../types/api';

function makePrize(overrides: Partial<LuckyDrawPrizeView> = {}): LuckyDrawPrizeView {
  return {
    id: 'prize-1',
    title: 'FCAJ T-Shirt',
    description: null,
    quantity: 1,
    display_order: 0,
    exclude_staff: true,
    exclude_speakers: false,
    exclude_prior_event_winners: true,
    active_winner_count: 0,
    remaining_slots: 1,
    eligible_count: 25,
    latest_round_number: 0,
    archived_at: null,
    created_at: '2026-12-01T10:00:00Z',
    updated_at: '2026-12-01T10:00:00Z',
    ...overrides,
  };
}

function makeWinner(overrides: Partial<LuckyDrawWinnerView> = {}): LuckyDrawWinnerView {
  return {
    winner_pid: 'win-1',
    prize_id: 'prize-1',
    prize_title: 'FCAJ T-Shirt',
    display_name: 'Le Quang Huy',
    ticket_suffix: '7C01',
    round_number: 1,
    slot_index: 0,
    eligible_pool_size: 25,
    status: 'won',
    drawn_at: '2026-12-01T11:00:00Z',
    claimed_at: null,
    forfeited_at: null,
    forfeit_reason: null,
    ...overrides,
  };
}

function makeOverview(overrides: Partial<LuckyDrawOverviewView> = {}): LuckyDrawOverviewView {
  return {
    event_id: 'ev-1',
    event_title: 'Da Nang Cloud Builders Meetup',
    event_status: 'published',
    checked_in_count: 25,
    last_check_in_at: '2026-12-01T10:50:00Z',
    active_staff_count: 2,
    prizes: [makePrize()],
    winners: [],
    ...overrides,
  };
}

describe('AdminLuckyDrawPresentPage', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(authContext, 'useAuth').mockReturnValue({
      user: {
        id: 'u-coorg',
        email: 'coorg@example.com',
        name: 'Co Organizer',
        role: 'user',
        status: 'active',
        email_verified: true,
        created_at: '2026-01-01T00:00:00Z',
        profile: {
          occupation_status: 'working',
          school_name: null,
          cloud_experience_band: '1_3',
          job_title: 'Organizer',
          company_name: null,
          linkedin_url: null,
          facebook_url: null,
          complete: true,
          missing_fields: [],
        },
        mfa_enabled: false,
        can_set_password: true,
      },
      loading: false,
      isAuthenticated: true,
      isAdmin: false,
      isVerified: true,
      hasEventStaffAccess: true,
      eventStaffRoles: ['co_organizer'],
      refresh: vi.fn(),
      setUser: vi.fn(),
      logout: vi.fn(),
    } as unknown as ReturnType<typeof authContext.useAuth>);
    vi.spyOn(offlineStore, 'getOfflinePackSummary').mockResolvedValue(null);
  });

  afterEach(() => {
    cleanup();
  });

  it('supports Space to draw, R to forfeit & redraw, assertive live region, and renders zero PII', async () => {
    const firstWinner = makeWinner();
    const secondWinner = makeWinner({
      winner_pid: 'win-2',
      display_name: 'Pham Thao Vy',
      ticket_suffix: '8E4B',
      round_number: 2,
    });

    vi.spyOn(luckyDrawApi, 'getLuckyDrawOverview')
      .mockResolvedValueOnce(makeOverview())
      .mockResolvedValueOnce(
        makeOverview({
          prizes: [makePrize({ active_winner_count: 1, remaining_slots: 0, eligible_count: 24 })],
          winners: [firstWinner],
        }),
      )
      .mockResolvedValue(
        makeOverview({
          prizes: [makePrize({ active_winner_count: 1, remaining_slots: 0, eligible_count: 23 })],
          winners: [
            secondWinner,
            { ...firstWinner, status: 'forfeited_absent', forfeited_at: '2026-12-01T11:02:00Z' },
          ],
        }),
      );

    const drawMock = vi.spyOn(luckyDrawApi, 'executeLuckyDraw').mockResolvedValue({
      prize: makePrize({ active_winner_count: 1, remaining_slots: 0, eligible_count: 24 }),
      winners: [firstWinner],
      remaining_slots: 0,
      eligible_count_after: 24,
      draw_request_id: '22222222-2222-4222-8222-222222222222',
      idempotent_replay: false,
    });

    const forfeitMock = vi.spyOn(luckyDrawApi, 'forfeitLuckyDrawWinner').mockResolvedValue({
      forfeited_winner: { ...firstWinner, status: 'forfeited_absent' },
      replacement_winner: secondWinner,
      prize: makePrize({ active_winner_count: 1, remaining_slots: 0, eligible_count: 23 }),
      eligible_count_after: 23,
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-1/lucky-draw/present']}>
        <Routes>
          <Route
            path="/admin/events/:eventId/lucky-draw/present"
            element={<AdminLuckyDrawPresentPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Da Nang Cloud Builders Meetup')).toBeInTheDocument();
    expect(screen.getByText(/Eligible checked-in pool: 25/)).toBeInTheDocument();

    // Non-admin co-organizer exits cleanly to /me/staff-events.
    expect(screen.getByRole('link', { name: /Exit presentation/i })).toHaveAttribute(
      'href',
      '/me/staff-events',
    );

    // Space inside <select> does NOT trigger draw.
    const select = screen.getByLabelText('Prize');
    fireEvent.keyDown(select, { code: 'Space', key: ' ' });
    expect(drawMock).not.toHaveBeenCalled();

    // Space on body triggers draw.
    fireEvent.keyDown(document.body, { code: 'Space', key: ' ' });
    await waitFor(() => expect(drawMock).toHaveBeenCalledTimes(1));

    expect((await screen.findAllByText('Le Quang Huy')).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(/Ticket …7C01/)).toBeInTheDocument();

    const liveRegions = document.querySelectorAll('[aria-live="assertive"]');
    expect(liveRegions.length).toBeGreaterThan(0);
    expect(liveRegions[0]?.textContent).toContain('Le Quang Huy');

    // Pressing R marks winner absent and draws replacement atomically.
    fireEvent.keyDown(document.body, { key: 'r' });
    await waitFor(() => expect(forfeitMock).toHaveBeenCalledTimes(1));
    expect((await screen.findAllByText('Pham Thao Vy')).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(/Ticket …8E4B/)).toBeInTheDocument();
    expect(container.textContent).not.toContain('@');
  });
});
