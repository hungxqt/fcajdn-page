import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AdminEventLuckyDrawTab } from './AdminEventLuckyDrawTab';
import * as luckyDrawApi from '../../lib/luckyDrawApi';
import * as offlineStore from '../../lib/offlineCheckInStore';
import type { LuckyDrawOverviewView, LuckyDrawPrizeView, LuckyDrawWinnerView } from '../../types/api';

function makePrize(overrides: Partial<LuckyDrawPrizeView> = {}): LuckyDrawPrizeView {
  return {
    id: 'prize-1',
    title: 'AWS Credits Voucher',
    description: 'Community giveaway',
    quantity: 2,
    display_order: 0,
    exclude_staff: true,
    exclude_speakers: false,
    exclude_prior_event_winners: true,
    active_winner_count: 0,
    remaining_slots: 2,
    eligible_count: 15,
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
    prize_title: 'AWS Credits Voucher',
    display_name: 'Nguyen Minh Anh',
    ticket_suffix: '9F2A',
    round_number: 1,
    slot_index: 0,
    eligible_pool_size: 15,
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
    event_title: 'AWS Community Meetup',
    event_status: 'published',
    checked_in_count: 15,
    last_check_in_at: '2026-12-01T10:45:00Z',
    active_staff_count: 2,
    prizes: [makePrize()],
    winners: [],
    ...overrides,
  };
}

describe('AdminEventLuckyDrawTab', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  // The warning counts the signed-in account's own records only (ADR-multi-account 3.10.5, R2).
  it('surfaces the own offline sync warning and clears it once synced', async () => {
    vi.spyOn(luckyDrawApi, 'getLuckyDrawOverview').mockResolvedValue(makeOverview());
    const offlineMock = vi
      .spyOn(offlineStore, 'getOfflinePackSummary')
      .mockResolvedValue({
        eventId: 'ev-1',
        downloadedAt: '2026-12-01T08:00:00Z',
        generatedAt: '2026-12-01T08:00:00Z',
        totalEntries: 20,
        pendingSyncCount: 3,
        syncClosesAt: '2026-12-02T08:00:00Z',
      });
    const syncSpy = vi.spyOn(luckyDrawApi, 'syncLocalOfflineCheckIns').mockImplementation(async () => {
      offlineMock.mockResolvedValue({
        eventId: 'ev-1',
        downloadedAt: '2026-12-01T08:00:00Z',
        generatedAt: '2026-12-01T08:00:00Z',
        totalEntries: 20,
        pendingSyncCount: 0,
        syncClosesAt: '2026-12-02T08:00:00Z',
      });
      return { syncedCount: 3, summary: null };
    });

    render(
      <MemoryRouter>
        <AdminEventLuckyDrawTab
          eventId="ev-1"
          eventTitle="AWS Community Meetup"
          eventStatus="published"
        />
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Your offline check-ins are not synced yet/i)).toBeInTheDocument();
    const syncBtn = screen.getByRole('button', { name: 'Sync 3 offline check-ins' });
    fireEvent.click(syncBtn);

    await waitFor(() => expect(syncSpy).toHaveBeenCalledWith('ev-1'));
    await waitFor(() =>
      expect(screen.queryByText(/Your offline check-ins are not synced yet/i)).not.toBeInTheDocument(),
    );
  });

  it('reuses stable draw_request_id across retries and supports claim + forfeit/redraw without PII', async () => {
    const initialWinner = makeWinner();
    const replacementWinner = makeWinner({
      winner_pid: 'win-2',
      display_name: 'Tran Bao Chau',
      ticket_suffix: '4D11',
      round_number: 2,
    });

    const getOverviewMock = vi
      .spyOn(luckyDrawApi, 'getLuckyDrawOverview')
      .mockResolvedValueOnce(makeOverview())
      .mockResolvedValueOnce(
        makeOverview({
          prizes: [makePrize({ active_winner_count: 1, remaining_slots: 1, eligible_count: 14 })],
          winners: [initialWinner],
        }),
      )
      .mockResolvedValue(
        makeOverview({
          prizes: [makePrize({ active_winner_count: 1, remaining_slots: 1, eligible_count: 13 })],
          winners: [
            replacementWinner,
            {
              ...initialWinner,
              status: 'forfeited_absent',
              forfeited_at: '2026-12-01T11:05:00Z',
              forfeit_reason: 'Not present in room',
            },
          ],
        }),
      );

    vi.spyOn(offlineStore, 'getOfflinePackSummary').mockResolvedValue(null);
    vi.spyOn(luckyDrawApi, 'generateDrawRequestId').mockReturnValue(
      '11111111-1111-4111-8111-111111111111',
    );

    const drawMock = vi
      .spyOn(luckyDrawApi, 'executeLuckyDraw')
      .mockRejectedValueOnce(new Error('Transient timeout'))
      .mockResolvedValueOnce({
        prize: makePrize({ active_winner_count: 1, remaining_slots: 1, eligible_count: 14 }),
        winners: [initialWinner],
        remaining_slots: 1,
        eligible_count_after: 14,
        draw_request_id: '11111111-1111-4111-8111-111111111111',
        idempotent_replay: false,
      });

    const forfeitMock = vi.spyOn(luckyDrawApi, 'forfeitLuckyDrawWinner').mockResolvedValue({
      forfeited_winner: { ...initialWinner, status: 'forfeited_absent' },
      replacement_winner: replacementWinner,
      prize: makePrize({ active_winner_count: 1, remaining_slots: 1, eligible_count: 13 }),
      eligible_count_after: 13,
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventLuckyDrawTab
          eventId="ev-1"
          eventTitle="AWS Community Meetup"
          eventStatus="published"
        />
      </MemoryRouter>,
    );

    const drawBtn = await screen.findByRole('button', { name: 'Draw winner' });
    fireEvent.click(drawBtn);
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Transient timeout'));

    // Retry must reuse the exact same draw_request_id.
    fireEvent.click(screen.getByRole('button', { name: 'Draw winner' }));
    await waitFor(() => expect(drawMock).toHaveBeenCalledTimes(2));
    expect(drawMock.mock.calls[0]?.[2]).toEqual({
      draw_request_id: '11111111-1111-4111-8111-111111111111',
      count: 1,
    });
    expect(drawMock.mock.calls[1]?.[2]).toEqual({
      draw_request_id: '11111111-1111-4111-8111-111111111111',
      count: 1,
    });

    expect(await screen.findByText('Nguyen Minh Anh')).toBeInTheDocument();
    expect(screen.getByText(/Ticket …9F2A/)).toBeInTheDocument();

    // Open Absent & redraw modal and confirm replacement.
    fireEvent.click(screen.getByRole('button', { name: /Absent & redraw/i }));
    const confirmRedrawBtn = await screen.findByRole('button', { name: 'Absent & redraw now' });
    fireEvent.click(confirmRedrawBtn);

    await waitFor(() =>
      expect(forfeitMock).toHaveBeenCalledWith(
        'ev-1',
        'win-1',
        expect.objectContaining({
          redraw_immediately: true,
          reason: 'Not present in room',
        }),
      ),
    );
    await waitFor(() => expect(getOverviewMock).toHaveBeenCalledTimes(3));
    expect(await screen.findByText('Tran Bao Chau')).toBeInTheDocument();
    expect(container.textContent).not.toContain('@');
  });
});
