import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearSession, saveSession } from '../../lib/storage';
import type { AdminEventSummaryView, EventStatus } from '../../types/api';
import { AdminEventsPage } from './AdminEventsPage';

function SearchEcho() {
  const loc = useLocation();
  return <div data-testid="search-echo">{loc.search}</div>;
}

function makeSummary(
  id: string,
  title: string,
  status: EventStatus,
  overrides: Partial<AdminEventSummaryView> = {},
): AdminEventSummaryView {
  return {
    id,
    title,
    status,
    starts_at: '2027-08-15T02:00:00Z',
    ends_at: '2027-08-15T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Room A',
      venue_address: 'HCMC',
      online_url: null,
    },
    capacity: 50,
    venue_capacity_limit: null,
    general_registered_count: status === 'draft' ? 0 : 12,
    extra_registered_count: 0,
    total_registered_count: status === 'draft' ? 0 : 12,
    allocated_extra_count: 0,
    active_allocated_extra_count: 0,
    effective_capacity: 50,
    eligible_general_pending_count: status === 'published' ? 2 : 0,
    stalled_pending_count: 0,
    stale_pending_count: 0,
    waitlisted_count: 0,
    registered_count: status === 'draft' ? 0 : 12,
    seats_remaining: status === 'draft' ? 50 : 38,
    registration_closes_at: null,
    registration_window: { closes_at: null, is_open: status === 'published', waitlist_available: false },
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: status === 'published',
    },
    speaker_materials_closes_at: null,
    max_speakers: 3,
    approved_speaker_count: status === 'draft' ? 0 : 1,
    pending_application_count: status === 'published' ? 2 : 0,
    banner_version: '0',
    banner: null,
    published_at: status === 'draft' ? null : '2027-01-01T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2027-01-02T00:00:00Z' : null,
    cancellation_reason: null,
    created_at: '2027-01-01T00:00:00Z',
    updated_at: '2027-01-01T00:00:00Z',
    ...overrides,
  };
}

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

describe('AdminEventsPage remove event flow', () => {
  beforeEach(() => {
    saveSession('admin-jwt', 3600);
  });

  afterEach(() => {
    cleanup();
    clearSession();
    vi.restoreAllMocks();
  });

  it('renders Remove actions across all statuses, cancels cleanly, and removes confirmed events from the list', async () => {
    let events: AdminEventSummaryView[] = [
      makeSummary('ev-draft', 'Draft Event', 'draft'),
      makeSummary('ev-pub', 'Published Event', 'published'),
      makeSummary('ev-done', 'Completed Event', 'completed'),
      makeSummary('ev-cancel', 'Canceled Event', 'cancelled'),
    ];
    const deletedIds: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/events?') && (!init?.method || init.method === 'GET')) {
        return jsonResponse({
          data: events,
          meta: { page: 1, page_size: 20, total_items: events.length, total_pages: 1 },
        });
      }
      if (init?.method === 'DELETE' && url.startsWith('/api/v1/admin/events/')) {
        const id = url.split('/').pop()!;
        deletedIds.push(id);
        events = events.filter((ev) => ev.id !== id);
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route path="/admin/events" element={<AdminEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Published Event')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    for (const title of ['Draft Event', 'Published Event', 'Completed Event', 'Canceled Event']) {
      expect(screen.getByRole('button', { name: `Remove ${title}` })).toBeInTheDocument();
    }

    // Cancel leaves the event untouched and returns focus to trigger
    const pubRemoveBtn = screen.getByRole('button', { name: 'Remove Published Event' });
    fireEvent.click(pubRemoveBtn);
    const firstDialog = await screen.findByRole('dialog');
    const keepBtn = within(firstDialog).getByRole('button', { name: 'Keep event' });
    expect(keepBtn).toHaveFocus();
    expect(within(firstDialog).getByText(/12 confirmed attendees/i)).toBeInTheDocument();
    fireEvent.click(keepBtn);

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(deletedIds).toEqual([]);

    // Confirm removal deletes the event and removes it from the rendered list
    fireEvent.click(screen.getByRole('button', { name: 'Remove Published Event' }));
    const confirmDialog = await screen.findByRole('dialog');
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Remove permanently' }));

    await waitFor(() => {
      expect(deletedIds).toEqual(['ev-pub']);
    });
    expect(await screen.findByText('Removed "Published Event".')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByText('Published Event')).toBeNull();
    });
    expect(screen.getByText('Draft Event')).toBeInTheDocument();
    expect(screen.getByText('Completed Event')).toBeInTheDocument();
    expect(screen.getByText('Canceled Event')).toBeInTheDocument();
  });

  it('surfaces API failure inside the confirmation modal and steps back a page when removing the last item on page 2', async () => {
    let failFirstDelete = true;
    const page1Events = [makeSummary('ev-1', 'Page One Event', 'published')];
    let page2Events = [makeSummary('ev-last', 'Last Page Two Event', 'completed')];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/events?') && (!init?.method || init.method === 'GET')) {
        const parsed = new URL(url, 'http://localhost');
        const reqPage = parsed.searchParams.get('page') || '1';
        const data = reqPage === '2' ? page2Events : page1Events;
        return jsonResponse({
          data,
          meta: {
            page: Number(reqPage),
            page_size: 20,
            total_items: page1Events.length + page2Events.length,
            total_pages: page2Events.length > 0 ? 2 : 1,
          },
        });
      }
      if (init?.method === 'DELETE' && url.endsWith('/api/v1/admin/events/ev-last')) {
        if (failFirstDelete) {
          failFirstDelete = false;
          return jsonResponse({ error: 'forbidden', description: 'Forbidden' }, 403);
        }
        page2Events = [];
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/events?page=2']}>
        <Routes>
          <Route
            path="/admin/events"
            element={
              <>
                <SearchEcho />
                <AdminEventsPage />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Last Page Two Event')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Remove Last Page Two Event' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove permanently' }));

    expect(
      await within(dialog).findByText('You do not have permission to do this.'),
    ).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove permanently' }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(await screen.findByText('Page One Event')).toBeInTheDocument();
    expect(screen.getByTestId('search-echo')).toHaveTextContent('page=1');
  });
});
