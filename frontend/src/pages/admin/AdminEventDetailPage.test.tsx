import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearSession, saveSession } from '../../lib/storage';
import type { EventStatus, EventView } from '../../types/api';
import { AdminEventDetailPage } from './AdminEventDetailPage';

function PathEcho() {
  const loc = useLocation();
  return <div data-testid="path-echo">{loc.pathname}</div>;
}

function makeEvent(status: EventStatus = 'draft'): EventView {
  return {
    id: 'ev-admin-1',
    title: 'Workshop Kiến Trúc Loco',
    description: 'Chi tiết workshop.',
    status,
    starts_at: '2027-08-15T02:00:00Z',
    ends_at: '2027-08-15T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Phòng Hội Thảo 2',
      venue_address: 'TP.HCM',
      online_url: null,
    },
    capacity: 80,
    registered_count: 15,
    seats_remaining: 65,
    registration_closes_at: null,
    registration_window: { closes_at: null, is_open: true, waitlist_available: false },
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 4,
    approved_speaker_count: 1,
    banner_version: '0',
    banner: null,
    published_at: status === 'draft' ? null : '2027-01-10T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2027-01-11T00:00:00Z' : null,
    cancellation_reason: null,
    created_at: '2027-01-01T00:00:00Z',
    updated_at: '2027-01-05T00:00:00Z',
    viewer: null,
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

describe('AdminEventDetailPage characterization suite', () => {
  beforeEach(() => {
    saveSession('admin-jwt', 3600);
  });

  afterEach(() => {
    cleanup();
    clearSession();
    vi.restoreAllMocks();
  });

  it('renders stats + Check-in link, switches attendees/submissions/notifications tabs, and executes publish & delete-draft modals', async () => {
    let ev = makeEvent('draft');
    let publishCalls = 0;
    let deleteCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}/publish`) && init?.method === 'POST') {
        publishCalls += 1;
        ev = makeEvent('published');
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && init?.method === 'DELETE') {
        deleteCalls += 1;
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      if (url.includes('/capacity')) {
        return jsonResponse({
          event_id: ev.id,
          event_status: ev.status,
          is_expired: false,
          base_capacity: 80,
          venue_capacity_limit: null,
          effective_venue_limit: 80,
          general_registered_count: 15,
          general_seats_remaining: 65,
          eligible_general_pending_count: 3,
          open_general_review_slots: 65,
          over_staged_general_pending_count: 0,
          targeted_pending_count: 0,
          allocated_extra_count: 0,
          active_allocated_extra_count: 0,
          consumed_extra_count: 0,
          expired_extra_count: 0,
          released_extra_count: 0,
          active_extra_capacity: 0,
          effective_capacity: 80,
          total_registered_count: 15,
          eligible_waitlist_count: 0,
          stalled_pending_count: 0,
          oldest_pending_age_seconds: null,
          pending_review_threshold_hours: 24,
          auto_promoted_count: 0,
          recent_audits: [],
        });
      }
      if (url.includes('/registrations')) {
        return jsonResponse({
          data: [
            {
              id: 'att-1',
              status: 'registered',
              applied_at: '2027-01-02T00:00:00Z',
              registered_at: '2027-01-03T00:00:00Z',
              attendee: { id: 'u-1', name: 'Phạm Bảo Anh', email: 'baoanh@example.com' },
              application: {
                reason: 'Muốn tìm hiểu kiến trúc Loco.',
                reviewed_by: null,
                reviewed_at: null,
                review_note: null,
              },
            },
          ],
          summary: {
            pending: 3,
            registered: 15,
            checked_in: 4,
            rejected: 0,
            cancelled: 0,
            capacity: 80,
            seats_remaining: 65,
          },
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      if (url.includes('/admin/speaker-submissions')) {
        return jsonResponse({
          data: [
            {
              id: 'sub-ev-1',
              topic_title: 'Scaling Rust Web Apps',
              status: 'pending',
              applicant: { id: 'u-2', name: 'Trần Văn Nam', email: 'nam@example.com' },
              has_file: false,
              submitted_at: '2027-01-02T00:00:00Z',
              updated_at: '2027-01-02T00:00:00Z',
            },
          ],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      if (url.includes('/notification-summary')) {
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
          outbox_attempts: 1,
          fanout_cursor: null,
          fanout_upper_bound: null,
          recipients_created: 12,
          total: 12,
          pending: 0,
          sending: 0,
          sent: 11,
          failed: 1,
          skipped: 0,
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
          <Route path="/admin/events" element={<PathEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Workshop Kiến Trúc Loco' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Check-in/i })).toHaveAttribute(
      'href',
      '/admin/check-in?event_id=ev-admin-1',
    );
    expect(screen.getByText('15 / 80')).toBeInTheDocument();
    expect(await screen.findByText('Phạm Bảo Anh')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // Switch to submissions tab
    fireEvent.click(screen.getByRole('tab', { name: /Speaker proposals/i }));
    expect(await screen.findByText('Scaling Rust Web Apps')).toBeInTheDocument();

    // Switch to notifications tab (draft summary fallback)
    fireEvent.click(screen.getByRole('tab', { name: /Email notifications/i }));
    expect(
      await screen.findByText(/No email delivery stats yet \(event is a draft\)/i),
    ).toBeInTheDocument();

    // Test remove event modal on draft first
    fireEvent.click(screen.getByRole('button', { name: /Remove event/i }));
    const deleteDialog = await screen.findByRole('dialog');
    fireEvent.click(within(deleteDialog).getByRole('button', { name: 'Remove permanently' }));
    await waitFor(() => {
      expect(deleteCalls).toBe(1);
    });
    expect(await screen.findByTestId('path-echo')).toHaveTextContent('/admin/events');

    // Re-render fresh draft instance to verify publish modal
    cleanup();
    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.click(await screen.findByRole('button', { name: /Publish/i }));
    const publishDialog = await screen.findByRole('dialog');
    fireEvent.click(within(publishDialog).getByRole('button', { name: 'Confirm publish' }));
    await waitFor(() => {
      expect(publishCalls).toBe(1);
    });
    expect(
      await screen.findByText(/Event published and notification emails queued/i),
    ).toBeInTheDocument();
  });

  it('validates cancel reason and executes cancel-event modal on published event', async () => {
    let ev = makeEvent('published');
    const cancelBodies: Record<string, unknown>[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}/cancel`) && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        cancelBodies.push(body);
        ev = makeEvent('cancelled');
        return jsonResponse(ev);
      }
      if (url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      if (url.includes('/notification-summary')) {
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
          outbox_attempts: 1,
          fanout_cursor: null,
          fanout_upper_bound: null,
          recipients_created: 5,
          total: 5,
          pending: 0,
          sending: 0,
          sent: 5,
          failed: 0,
          skipped: 0,
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByRole('button', { name: /Cancel event/i }));
    const dialog = await screen.findByRole('dialog');

    fireEvent.change(within(dialog).getByLabelText(/Cancellation reason/i), {
      target: { value: 'Địa điểm bảo trì khẩn cấp' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm cancellation' }));

    await waitFor(() => {
      expect(cancelBodies).toEqual([{ reason: 'Địa điểm bảo trì khẩn cấp' }]);
    });
    expect(await screen.findByText('Event canceled.')).toBeInTheDocument();
  });

  it('allows removing a published event after confirmation and redirects to /admin/events', async () => {
    const ev = makeEvent('published');
    let deleteCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && init?.method === 'DELETE') {
        deleteCalls += 1;
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      if (url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      if (url.includes('/notification-summary')) {
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
          outbox_attempts: 1,
          fanout_cursor: null,
          fanout_upper_bound: null,
          recipients_created: 5,
          total: 5,
          pending: 0,
          sending: 0,
          sent: 5,
          failed: 0,
          skipped: 0,
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
          <Route path="/admin/events" element={<PathEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('button', { name: /Cancel event/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Remove event/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('button', { name: 'Keep event' })).toHaveFocus();
    expect(within(dialog).getByText(/15 confirmed attendees/i)).toBeInTheDocument();
    expect(
      within(dialog).getByText(/does not send cancellation emails to attendees/i),
    ).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove permanently' }));
    await waitFor(() => {
      expect(deleteCalls).toBe(1);
    });
    expect(await screen.findByTestId('path-echo')).toHaveTextContent('/admin/events');
  });
});
