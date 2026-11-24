import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { clearOfflineCheckInState, sha256TicketCode } from '../../lib/offlineCheckInStore';

describe('Offline Check-In Pack & Reconciliation Sync UI', () => {
  beforeEach(async () => {
    await clearOfflineCheckInState();
    clearCsrfToken();
    Object.defineProperty(window.navigator, 'onLine', {
      configurable: true,
      value: true,
    });
  });

  afterEach(async () => {
    await clearOfflineCheckInState();
    vi.restoreAllMocks();
    clearCsrfToken();
    Object.defineProperty(window.navigator, 'onLine', {
      configurable: true,
      value: true,
    });
    cleanup();
  });

  it('downloads pack, verifies manual ticket offline when offline, and syncs on reconnect with conflict summary', async () => {
    setCsrfToken('csrf-admin');
    const now = Date.now();
    const startsAt = new Date(now - 30 * 60_000).toISOString();
    const endsAt = new Date(now + 2 * 3600_000).toISOString();
    const ticketCode = '112233445566778899AA';
    const ticketHash = await sha256TicketCode(ticketCode);

    const event = {
      id: 'ev-offline-1',
      title: 'Offline Gate Event',
      status: 'published',
      starts_at: startsAt,
      ends_at: endsAt,
      timezone: 'Asia/Ho_Chi_Minh',
      location: { type: 'in_person', venue_name: 'Hall B', venue_address: null, online_url: null },
      capacity: 50,
      registered_count: 10,
      seats_remaining: 40,
      registration_opens_at: null,
      registration_closes_at: null,
      registration_window: { opens_at: null, closes_at: null, is_open: true },
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      speaker_materials_closes_at: null,
      max_speakers: null,
      approved_speaker_count: 0,
      banner_version: '0',
      banner: null,
      published_at: startsAt,
      cancelled_at: null,
      cancellation_reason: null,
      has_recap: false,
      has_recording: false,
      created_at: startsAt,
      updated_at: startsAt,
      intake_questions: [],
      recap_markdown: null,
      recording_url: null,
      viewer: null,
    };

    const syncBodies: Array<{ entries: Array<{ ticket_id: string; method: string; scanned_at: string }> }> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
            email: 'admin@example.com',
            name: 'Gate Admin',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [event],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-offline-1') {
        return new Response(JSON.stringify(event), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events/ev-offline-1/check-ins?')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
            next_cursor: null,
            summary: { checked_in_total: 0, checked_in_attendees: 0, checked_in_speakers: 0 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-offline-1/check-in-pack') {
        return new Response(
          JSON.stringify({
            event: {
              id: 'ev-offline-1',
              title: 'Offline Gate Event',
              starts_at: startsAt,
              ends_at: endsAt,
              check_in_opens_at: new Date(now - 150 * 60_000).toISOString(),
              check_in_closes_at: endsAt,
              sync_closes_at: new Date(now + 26 * 3600_000).toISOString(),
            },
            generated_at: new Date(now).toISOString(),
            entries: [
              {
                ticket_code_hash: ticketHash,
                participant_name: 'Tran Thi B',
                type: 'attendee',
                checked_in_at: null,
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-offline-1/check-ins/sync') {
        const parsed = JSON.parse(String(init?.body ?? '{}'));
        syncBodies.push(parsed);
        return new Response(
          JSON.stringify({
            checked_in_count: 1,
            already_checked_in_count: 0,
            conflict_count: 0,
            results: [
              {
                ticket_id: ticketCode,
                outcome: 'checked_in',
                reason: null,
                receipt: {
                  result: 'checked_in',
                  ticket_id: ticketCode,
                  participant: { name: 'Tran Thi B', type: 'attendee' },
                  check_in: {
                    id: 'ci-1',
                    method: 'manual',
                    checked_in_at: parsed.entries[0].scanned_at,
                    checked_in_by: { id: 'u-admin', name: 'Gate Admin' },
                  },
                },
              },
            ],
            summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-offline-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const downloadBtn = await screen.findByRole('button', { name: /Download offline pack/i });
    fireEvent.click(downloadBtn);

    expect(await screen.findByText(/Offline pack ready \(1 tickets\)/i)).toBeInTheDocument();

    // Go offline
    Object.defineProperty(window.navigator, 'onLine', {
      configurable: true,
      value: false,
    });
    await act(async () => {
      window.dispatchEvent(new Event('offline'));
    });
    expect(await screen.findByText(/Offline mode/i)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Ticket code/i), { target: { value: ticketCode } });
    fireEvent.click(screen.getByRole('button', { name: /Check-in/i }));

    expect(await screen.findByText(/Tran Thi B checked in/i)).toBeInTheDocument();
    expect(await screen.findByText(/Queued offline · pending sync/i)).toBeInTheDocument();
    expect(await screen.findByText(/1 queued offline/i)).toBeInTheDocument();

    // Reconnect online -> automatic sync triggers
    Object.defineProperty(window.navigator, 'onLine', {
      configurable: true,
      value: true,
    });
    await act(async () => {
      window.dispatchEvent(new Event('online'));
    });

    await waitFor(() => expect(syncBodies).toHaveLength(1));
    expect(syncBodies[0].entries[0].ticket_id).toBe(ticketCode);
    expect(await screen.findByText(/1 checked in/i)).toBeInTheDocument();
  });
});
