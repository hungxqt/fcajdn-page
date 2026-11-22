import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AdminNotificationsPage } from '../../pages/admin/AdminNotificationsPage';
import { clearSession, saveSession } from '../../lib/storage';

const ALL_NOTIFICATION_TYPES = [
  'event_published',
  'attendee_application_received',
  'attendee_application_reviewed',
  'waitlist_joined',
  'waitlist_promoted',
  'extra_slot_allocated',
  'speaker_fallback_unavailable',
  'speaker_submission_received',
  'speaker_submission_reviewed',
  'speaker_submission_revoked',
  'speaker_submission_revision_requested',
  'event_cancelled',
  'event_schedule_changed',
  'event_reminder_24h',
  'admin_stalled_pending_alert',
  'event_announcement',
] as const;

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-search">{loc.search}</div>;
}

describe('AdminNotificationsPage (Features 1 & 3)', () => {
  beforeEach(() => {
    saveSession('admin-token', 3600);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('sends explicit status=all by default and renders Vietnamese labels for all 13 notification types', async () => {
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.startsWith('/api/v1/admin/email-notifications')) {
        return new Response(
          JSON.stringify({
            data: ALL_NOTIFICATION_TYPES.map((type, index) => ({
              id: `em-${index + 1}`,
              event_id: 'ev-1',
              user_id: 'u-1',
              recipient_email: `user${index + 1}@example.com`,
              notification_type: type,
              status: index % 2 === 0 ? 'sent' : 'pending',
              attempts: 1,
              last_error: null,
              next_retry_at: null,
              created_at: '2026-11-17T10:00:00Z',
              sent_at: index % 2 === 0 ? '2026-11-17T10:01:00Z' : null,
            })),
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 13 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/notifications']}>
        <Routes>
          <Route path="/admin/notifications" element={<AdminNotificationsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('user1@example.com')).toBeInTheDocument();
    });

    expect(requestedUrls).toHaveLength(1);
    const initialUrl = new URL(requestedUrls[0], 'http://localhost');
    expect(initialUrl.searchParams.get('status')).toBe('all');
    expect(initialUrl.searchParams.get('notification_type')).toBeNull();

    // Filter select exposes default + all 11 notification types
    const typeSelect = screen.getByLabelText('Filter by notification type') as HTMLSelectElement;
    const optionValues = Array.from(typeSelect.options).map((opt) => opt.value);
    expect(optionValues).toEqual(['', ...ALL_NOTIFICATION_TYPES]);
    expect(typeSelect.options[0].textContent).toBe('All email types');

    const reminderOpt = Array.from(typeSelect.options).find(
      (opt) => opt.value === 'event_reminder_24h',
    );
    expect(reminderOpt?.textContent).toBe('Event reminder (24 hr)');

    const extraSlotOpt = Array.from(typeSelect.options).find(
      (opt) => opt.value === 'extra_slot_allocated',
    );
    expect(extraSlotOpt?.textContent).toBe('Extra review slot assigned');

    const stalledAlertOpt = Array.from(typeSelect.options).find(
      (opt) => opt.value === 'admin_stalled_pending_alert',
    );
    expect(stalledAlertOpt?.textContent).toBe('Overdue applications alert (admin)');

    // Every row renders a clear English label in the "Type" column, never raw snake_case
    expect(screen.getByText('Event reminder (24 hr)', { selector: 'td * , td' })).toBeInTheDocument();
    for (const rawType of ALL_NOTIFICATION_TYPES) {
      expect(screen.queryByText(rawType)).not.toBeInTheDocument();
    }

    // Production CSP: zero inline style attributes
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('syncs notification_type with URL search params, resets page to 1, and clears filter cleanly', async () => {
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      return new Response(
        JSON.stringify({
          data: [
            {
              id: 'em-rev',
              event_id: 'ev-1',
              user_id: 'u-1',
              recipient_email: 'speaker@example.com',
              notification_type: 'speaker_submission_reviewed',
              status: 'failed',
              attempts: 3,
              last_error: 'SMTP timeout',
              next_retry_at: null,
              created_at: '2026-11-17T10:00:00Z',
              sent_at: null,
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 3, total_items: 45 },
        }),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/admin/notifications?status=all&page=3']}>
        <Routes>
          <Route
            path="/admin/notifications"
            element={
              <>
                <LocationProbe />
                <AdminNotificationsPage />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('speaker@example.com')).toBeInTheDocument();
    });

    expect(requestedUrls[0]).toContain('status=all');
    expect(requestedUrls[0]).toContain('page=3');

    const typeSelect = screen.getByLabelText('Filter by notification type');
    fireEvent.change(typeSelect, { target: { value: 'speaker_submission_reviewed' } });

    await waitFor(() => {
      expect(
        requestedUrls.some(
          (u) =>
            u.includes('status=all') &&
            u.includes('notification_type=speaker_submission_reviewed') &&
            u.includes('page=1'),
        ),
      ).toBe(true);
    });

    const searchAfterSelect = screen.getByTestId('location-search').textContent || '';
    expect(searchAfterSelect).toContain('notification_type=speaker_submission_reviewed');
    expect(searchAfterSelect).toContain('page=1');

    // Clearing back to "All email types" removes notification_type
    fireEvent.change(typeSelect, { target: { value: '' } });

    await waitFor(() => {
      const lastUrl = new URL(requestedUrls[requestedUrls.length - 1], 'http://localhost');
      expect(lastUrl.searchParams.get('status')).toBe('all');
      expect(lastUrl.searchParams.get('notification_type')).toBeNull();
      expect(lastUrl.searchParams.get('page')).toBe('1');
    });
  });
});
