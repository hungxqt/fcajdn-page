import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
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
    venue_capacity_limit: 100,
    finalized_at: null,
    stale_pending_count: 0,
    registered_count: status === 'draft' ? 0 : 12,
    seats_remaining: status === 'draft' ? 50 : 38,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: status === 'published' },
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
    has_recap: false,
    has_recording: false,
    series: null,
    topic_tags: [],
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
    setCsrfToken('csrf-admin');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('keeps completed-event actions compact, shows the speaker count, and clamps the full title', async () => {
    const title = 'FIRST CLOUD AI JOURNEY COMMUNITY EVENT WITH A VERY LONG UPPERCASE TITLE';
    const event = makeSummary('ev-long', title, 'completed', {
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      approved_speaker_count: 2,
      max_speakers: 4,
    });
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      await jsonResponse({ data: [event], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 } }),
    );

    render(<MemoryRouter><AdminEventsPage /></MemoryRouter>);

    const titleLink = await screen.findByRole('link', { name: title });
    expect(titleLink).toHaveAttribute('title', title);
    expect(titleLink).toHaveClass('line-clamp-2');
    expect(screen.getByRole('columnheader', { name: 'Event' })).toHaveClass('w-full');
    const row = within(titleLink.closest('tr')!);
    expect(row.getByText('2 / 4')).toBeInTheDocument();
    expect(row.queryByText('Off')).not.toBeInTheDocument();
    const details = row.getByRole('link', { name: 'Details for ' + title });
    expect(details).toHaveAttribute('href', '/admin/events/ev-long');
    expect(details.parentElement).toHaveClass('whitespace-nowrap');
    expect(row.getByRole('button', { name: 'More actions for ' + title })).toBeInTheDocument();
    expect(row.queryByRole('link', { name: 'Edit ' + title })).toBeNull();
    expect(row.queryByRole('menuitem', { name: 'Remove' })).not.toBeInTheDocument();
  });

  it('keeps mobile titles clamped and reveals the speaker count and secondary actions on demand', async () => {
    vi.stubGlobal('matchMedia', vi.fn().mockReturnValue({
      matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn(),
    }));
    const title = 'VERY LONG PUBLISHED EVENT NAME FOR A NARROW SCREEN';
    const event = makeSummary('ev-mobile', title, 'published', { max_speakers: null });
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      await jsonResponse({ data: [event], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 } }),
    );

    render(<MemoryRouter><AdminEventsPage /></MemoryRouter>);

    const titleLink = await screen.findByRole('link', { name: title });
    expect(titleLink).toHaveAttribute('href', '/admin/events/ev-mobile');
    expect(titleLink).toHaveAttribute('title', title);
    expect(titleLink).toHaveClass('line-clamp-2');
    const summary = screen.getByText('Details and actions');
    expect(summary.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(summary);
    expect(screen.getByText('Speakers: 1')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Edit ' + title })).toHaveAttribute('href', '/admin/events/ev-mobile/edit');
    expect(screen.getByRole('button', { name: 'More actions for ' + title })).toBeInTheDocument();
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
      expect(screen.getByRole('button', { name: `More actions for ${title}` })).toBeInTheDocument();
    }

    // Cancel leaves the event untouched and returns focus to trigger
    const pubRemoveBtn = screen.getByRole('button', { name: 'More actions for Published Event' });
    fireEvent.keyDown(pubRemoveBtn, { key: 'Enter' });
    const removeAction = await screen.findByRole('menuitem', { name: 'Remove' });
    fireEvent.keyDown(removeAction, { key: 'Escape' });
    await waitFor(() => expect(pubRemoveBtn).toHaveFocus());
    expect(deletedIds).toEqual([]);
    fireEvent.keyDown(pubRemoveBtn, { key: 'Enter' });
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove' }));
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
    fireEvent.keyDown(pubRemoveBtn, { key: 'Enter' });
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove' }));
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

    const lastEvent = await screen.findByRole('link', { name: 'Last Page Two Event' });
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(lastEvent) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(lastEvent) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Previous' }));
    expect(await screen.findByRole('link', { name: 'Page One Event' })).toBeInTheDocument();
    expect(top.parentElement).toHaveFocus();
    fireEvent.click(within(top).getByRole('button', { name: 'Next' }));

    fireEvent.keyDown(await screen.findByRole('button', { name: 'More actions for Last Page Two Event' }), { key: 'Enter' });
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove' }));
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
