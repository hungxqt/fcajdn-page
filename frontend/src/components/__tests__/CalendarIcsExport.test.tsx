import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { EventParticipationView } from '../me/EventParticipationView';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

function makeEvent(status: 'draft' | 'published' | 'completed' | 'cancelled') {
  return {
    id: `ev-${status}`,
    title: `Event ${status}`,
    description: 'Event details',
    status,
    starts_at: '2026-12-25T02:00:00Z',
    ends_at: '2026-12-25T05:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_closes_at: null,
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    published_at: status === 'draft' ? null : '2026-11-01T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2026-11-10T00:00:00Z' : null,
    cancellation_reason: status === 'cancelled' ? 'Postponed' : null,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    viewer: { participation: null, can_manage: true },
  };
}

describe('CalendarIcsExport UI (Feature 3)', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:http://localhost/cal.ics');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('offers the .ics export as "Add to calendar" before the event and "Update your calendar" once cancelled (hidden on draft and completed), guards double clicks, and surfaces inline errors', async () => {
    let currentStatus: 'draft' | 'published' | 'completed' | 'cancelled' = 'draft';
    let icsCalls = 0;
    let resolveIcs!: (res: Response) => void;
    let failIcs = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/events/') && url.endsWith('/calendar.ics')) {
        icsCalls += 1;
        if (failIcs) {
          return Promise.resolve(
            new Response(
              JSON.stringify({ error: 'service_unavailable', description: 'Busy' }),
              { status: 503, headers: { 'Content-Type': 'application/json' } },
            ),
          );
        }
        return new Promise<Response>((resolve) => {
          resolveIcs = resolve;
        });
      }
      if (url.startsWith('/api/v1/events/') && url.includes('/program')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
            { status: 200 },
          ),
        );
      }
      if (url.startsWith('/api/v1/events/')) {
        return Promise.resolve(new Response(JSON.stringify(makeEvent(currentStatus)), { status: 200 }));
      }
      return Promise.resolve(new Response('{}', { status: 404 }));
    });

    // Draft event hides .ics export
    const draftView = render(
      <MemoryRouter initialEntries={['/events/ev-draft']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Event draft')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /(Add to|Update your) calendar/i })).not.toBeInTheDocument();
    draftView.unmount();

    // A finished event has nothing left to add to a calendar. A cancelled one keeps the export so an
    // entry added earlier can be updated to "cancelled".
    const calendarLabel = { completed: null, cancelled: /Update your calendar \(downloads an \.ics file\)/i } as const;
    for (const st of ['completed', 'cancelled'] as const) {
      currentStatus = st;
      const view = render(
        <MemoryRouter initialEntries={[`/events/ev-${st}`]}>
          <AuthProvider>
            <Routes>
              <Route path="/events/:eventId" element={<EventDetailPage />} />
            </Routes>
          </AuthProvider>
        </MemoryRouter>,
      );
      expect(await screen.findByRole('heading', { level: 1, name: `Event ${st}` })).toBeInTheDocument();
      const label = calendarLabel[st];
      if (label) expect(screen.getByRole('button', { name: label })).toBeInTheDocument();
      else expect(screen.queryByRole('button', { name: /(Add to|Update your) calendar/i })).not.toBeInTheDocument();
      view.unmount();
    }

    // Published event: loading guard + inline error alert
    currentStatus = 'published';
    const pubView = render(
      <MemoryRouter initialEntries={['/events/ev-published']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const icsBtn = await screen.findByRole('button', { name: /Add to calendar \(downloads an \.ics file\)/i });
    fireEvent.click(icsBtn);
    fireEvent.click(icsBtn);
    expect(icsCalls).toBe(1);
    expect(icsBtn).toHaveAttribute('aria-disabled', 'true');
    expect(icsBtn).not.toBeDisabled();

    resolveIcs(
      new Response('BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n', {
        status: 200,
        headers: { 'Content-Type': 'text/calendar; charset=utf-8' },
      }),
    );

    const readyBtn = await screen.findByRole('button', { name: /Add to calendar \(downloads an \.ics file\)/i });
    expect(readyBtn).not.toBeDisabled();

    failIcs = true;
    fireEvent.click(readyBtn);
    expect(await screen.findByText(/temporarily unavailable/i)).toBeInTheDocument();
    expect(pubView.container.querySelector('[style]')).toBeNull();
  });

  it('renders "Add to calendar" in the event view ONLY for registered attendees and approved speakers across published, completed, and cancelled events', async () => {
    setCsrfToken('csrf-participant');
    const downloadedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-1',
            email: 'u1@example.com',
            name: 'User One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.endsWith('/calendar.ics')) {
        downloadedUrls.push(url);
        return new Response('BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n', {
          status: 200,
          headers: { 'Content-Type': 'text/calendar; charset=utf-8' },
        });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-ok',
                status: 'registered',
                effective_status: 'registered',
                registered_at: '2026-11-15T10:00:00Z',
                cancelled_at: null,
                can_cancel_until: '2026-12-24T00:00:00Z',
                event: {
                  id: 'ev-reg-pub',
                  title: 'Confirmed Published Event',
                  status: 'published',
                  starts_at: '2026-12-25T02:00:00Z',
                  ends_at: '2026-12-25T05:00:00Z',
                },
              },
              {
                id: 'reg-pending',
                status: 'pending',
                effective_status: 'pending',
                registered_at: null,
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: 'ev-pending',
                  title: 'Pending Event',
                  status: 'published',
                  starts_at: '2026-12-26T02:00:00Z',
                  ends_at: '2026-12-26T05:00:00Z',
                },
              },
              {
                id: 'reg-rej',
                status: 'rejected',
                effective_status: 'rejected',
                registered_at: null,
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: 'ev-rej',
                  title: 'Rejected Event',
                  status: 'published',
                  starts_at: '2026-12-28T02:00:00Z',
                  ends_at: '2026-12-28T05:00:00Z',
                },
              },
              {
                id: 'reg-canc',
                status: 'cancelled',
                effective_status: 'cancelled',
                registered_at: '2026-11-15T10:00:00Z',
                cancelled_at: '2026-11-16T10:00:00Z',
                can_cancel_until: null,
                event: {
                  id: 'ev-canc',
                  title: 'Cancelled Reg Event',
                  status: 'published',
                  starts_at: '2026-12-29T02:00:00Z',
                  ends_at: '2026-12-29T05:00:00Z',
                },
              },
              {
                id: 'reg-completed-ev',
                status: 'registered',
                effective_status: 'event_completed',
                registered_at: '2026-10-01T10:00:00Z',
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: 'ev-comp',
                  title: 'Completed Event',
                  status: 'completed',
                  starts_at: '2026-10-10T02:00:00Z',
                  ends_at: '2026-10-10T05:00:00Z',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 6 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'sub-app-pub',
                participation_id: 'part-1',
                event: {
                  id: 'ev-spk-pub',
                  title: 'Approved Speaker Published Event',
                  status: 'published',
                  starts_at: '2026-12-25T02:00:00Z',
                },
                topic_title: 'Approved Talk',
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'approved',
                effective_status: 'approved',
                review_note: null,
                can_edit: false,
                can_manage_files: true,
                file: null,
                submitted_at: '2026-11-01T00:00:00Z',
                reviewed_at: '2026-11-05T00:00:00Z',
                updated_at: '2026-11-05T00:00:00Z',
              },
              {
                id: 'sub-pend-pub',
                participation_id: 'part-2',
                event: {
                  id: 'ev-spk-pend',
                  title: 'Pending Speaker Event',
                  status: 'published',
                  starts_at: '2026-12-26T02:00:00Z',
                },
                topic_title: 'Pending Talk',
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'pending',
                effective_status: 'pending',
                review_note: null,
                can_edit: true,
                can_manage_files: true,
                file: null,
                submitted_at: '2026-11-01T00:00:00Z',
                reviewed_at: null,
                updated_at: '2026-11-01T00:00:00Z',
              },
              {
                id: 'sub-app-comp',
                participation_id: 'part-3',
                event: {
                  id: 'ev-spk-comp',
                  title: 'Completed Speaker Event',
                  status: 'completed',
                  starts_at: '2026-10-01T02:00:00Z',
                },
                topic_title: 'Past Approved Talk',
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'approved',
                effective_status: 'event_completed',
                review_note: null,
                can_edit: false,
                can_manage_files: false,
                file: null,
                submitted_at: '2026-09-01T00:00:00Z',
                reviewed_at: '2026-09-05T00:00:00Z',
                updated_at: '2026-09-05T00:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const openView = (eventId: string) =>
      render(
        <MemoryRouter initialEntries={[`/me/events/${eventId}`]}>
          <AuthProvider>
            <Routes>
              <Route path="/me/events/:eventId" element={<EventParticipationView />} />
            </Routes>
          </AuthProvider>
        </MemoryRouter>,
      );
    const calendarButtons = () => screen.queryAllByRole('button', { name: /Add to calendar/i });

    // Attendee rows: only the registered, upcoming, published event offers the calendar download. The completed
    // event is past (owner decision: no calendar action on past attendee rows); pending, rejected and cancelled rows never do.
    const registeredView = openView('ev-reg-pub');
    expect(await screen.findByRole('heading', { level: 1, name: 'Confirmed Published Event' })).toBeInTheDocument();
    const registeredButtons = await screen.findAllByRole('button', { name: /Add to calendar/i });
    expect(registeredButtons).toHaveLength(1);
    fireEvent.click(registeredButtons[0]);
    await waitFor(() => {
      expect(downloadedUrls).toEqual(['/api/v1/events/ev-reg-pub/calendar.ics']);
    });
    registeredView.unmount();

    for (const [eventId, title] of [
      ['ev-pending', 'Pending Event'],
      ['ev-rej', 'Rejected Event'],
      ['ev-canc', 'Cancelled Reg Event'],
      ['ev-comp', 'Completed Event'],
      ['ev-spk-pend', 'Pending Speaker Event'],
    ] as const) {
      const view = openView(eventId);
      expect(await screen.findByRole('heading', { level: 1, name: title })).toBeInTheDocument();
      expect(calendarButtons()).toHaveLength(0);
      view.unmount();
    }

    // Approved speakers: published and completed events both offer the calendar download.
    const speakerPub = openView('ev-spk-pub');
    expect(await screen.findByRole('heading', { level: 1, name: 'Approved Speaker Published Event' })).toBeInTheDocument();
    const speakerPubButtons = await screen.findAllByRole('button', { name: /Add to calendar/i });
    expect(speakerPubButtons).toHaveLength(1);
    fireEvent.click(speakerPubButtons[0]);
    speakerPub.unmount();

    const speakerComp = openView('ev-spk-comp');
    expect(await screen.findByRole('heading', { level: 1, name: 'Completed Speaker Event' })).toBeInTheDocument();
    const speakerCompButtons = await screen.findAllByRole('button', { name: /Add to calendar/i });
    expect(speakerCompButtons).toHaveLength(1);
    fireEvent.click(speakerCompButtons[0]);

    await waitFor(() => {
      expect(downloadedUrls).toEqual([
        '/api/v1/events/ev-reg-pub/calendar.ics',
        '/api/v1/events/ev-spk-pub/calendar.ics',
        '/api/v1/events/ev-spk-comp/calendar.ics',
      ]);
    });

    const container = speakerComp.container;
    expect(container.querySelector('[style]')).toBeNull();
  });
});
