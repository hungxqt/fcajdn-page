import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken } from '../../lib/csrf';
import { sha256TicketCode } from '../../lib/offlineCheckInStore';
import {
  EVENT_E,
  installOfflineServer,
  installOfflineTestEnvironment,
  jsonError,
  makeTestUser,
  OWNER_A,
  pendingRecordsOf,
  uninstallOfflineTestEnvironment,
  type OfflineFakeServer,
  type OfflineTestEnvironment,
} from '../../lib/__tests__/offlineTestUtils';
import type { CheckInPackResponse } from '../../types/api';

// Rewritten for the v2 store (D11): the desk runs as a server-confirmed account (a UUID pid), and
// IndexedDB is the injected Map backend because jsdom has none.

const ticketCode = '112233445566778899AA';
let env: OfflineTestEnvironment;
let server: OfflineFakeServer;
let pack: CheckInPackResponse;
let packAnswer: () => Response;

function setOnline(online: boolean) {
  Object.defineProperty(window.navigator, 'onLine', { configurable: true, value: online });
}

beforeEach(async () => {
  env = installOfflineTestEnvironment(new Date().toISOString(), { realClock: true });
  clearCsrfToken();
  setOnline(true);
  const now = Date.now();
  const startsAt = new Date(now - 30 * 60_000).toISOString();
  const endsAt = new Date(now + 2 * 3600_000).toISOString();
  const event = {
    id: EVENT_E,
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
  pack = {
    event: {
      id: EVENT_E,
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
        ticket_code_hash: await sha256TicketCode(ticketCode),
        participant_name: 'Tran Thi B',
        masked_email: 't***@example.test',
        affiliation: null,
        type: 'attendee',
        checked_in_at: null,
      },
    ],
  };
  packAnswer = () => Response.json(pack);
  server = installOfflineServer(env, { ...makeTestUser(OWNER_A, 'Gate Admin'), role: 'admin' });
  server.responders.push((req) => {
    if (req.url.startsWith('/api/v1/admin/events?')) {
      return Response.json({ data: [event], meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 } });
    }
    if (req.url === `/api/v1/events/${EVENT_E}`) return Response.json(event);
    if (req.url.startsWith(`/api/v1/admin/events/${EVENT_E}/check-ins?`)) {
      return Response.json({
        data: [],
        meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
        next_cursor: null,
        summary: { checked_in_total: 0, checked_in_attendees: 0, checked_in_speakers: 0 },
      });
    }
    if (req.url === `/api/v1/admin/events/${EVENT_E}/check-ins/progress`) {
      return Response.json({ checked_in_attendees: 0, confirmed_attendees: 1, checked_in_speakers: 0, approved_speakers: 0 });
    }
    if (req.url === `/api/v1/admin/events/${EVENT_E}/check-in-pack`) return packAnswer();
    return undefined;
  });
});

afterEach(() => {
  cleanup();
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
  clearCsrfToken();
  setOnline(true);
});

function renderDesk() {
  render(
    <MemoryRouter initialEntries={[`/admin/check-in?event_id=${EVENT_E}`]}>
      <AuthProvider>
        <AppRoutes />
      </AuthProvider>
    </MemoryRouter>,
  );
}

async function checkInOffline() {
  fireEvent.click(await screen.findByRole('button', { name: /Download offline pack/i }));
  expect(await screen.findByText(/Offline pack ready \(1 tickets\)/i)).toBeInTheDocument();
  setOnline(false);
  await act(async () => {
    window.dispatchEvent(new Event('offline'));
  });
  expect(await screen.findByText(/Offline mode/i)).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText(/Ticket code/i), { target: { value: ticketCode } });
  fireEvent.click(screen.getByRole('button', { name: /Check-in/i }));
  expect(await screen.findByText(/Tran Thi B checked in/i)).toBeInTheDocument();
  expect(await screen.findByText(/Queued offline · pending sync/i)).toBeInTheDocument();
  expect(await screen.findByText(/1 queued offline/i)).toBeInTheDocument();
}

describe('Offline Check-In Pack & Reconciliation Sync UI', () => {
  it('downloads the pack, verifies a ticket offline as the signed-in account, and syncs on reconnect', async () => {
    renderDesk();
    await checkInOffline();
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(1);
    expect(await screen.findByText(/1 check-in recorded offline is waiting to sync \(until/)).toBeInTheDocument();

    setOnline(true);
    await act(async () => {
      window.dispatchEvent(new Event('online'));
    });
    await waitFor(() => expect(server.syncRequests()).toHaveLength(1));
    const [sync] = server.syncRequests();
    expect(sync.headers.get('X-Account-Context')).toBe(OWNER_A);
    expect((sync.body as { entries: Array<{ ticket_id: string }> }).entries[0].ticket_id).toBe(ticketCode);
    expect(await screen.findByText(/1 checked in/i)).toBeInTheDocument();
    await waitFor(() => expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(0));
  });

  it('MA-T13-25: a pack download answering check_in_window_closed purges the roster and keeps the queued check-in', async () => {
    renderDesk();
    await checkInOffline();
    setOnline(true);
    // Keep the record queued: the sync endpoint is unreachable for now.
    server.responders.unshift((req) => (req.url.endsWith('/check-ins/sync') ? jsonError(503, 'service_unavailable') : undefined));
    await act(async () => {
      window.dispatchEvent(new Event('online'));
    });
    await waitFor(() => expect(server.syncRequests().length).toBeGreaterThan(0));

    packAnswer = () => jsonError(409, 'check_in_window_closed');
    fireEvent.click(await screen.findByRole('button', { name: /Refresh offline pack/i }));
    await waitFor(() => expect(screen.queryByText(/Offline pack ready/i)).not.toBeInTheDocument());
    expect(env.data.get('rosters')?.size ?? 0).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(1);
    expect(screen.getByText(/1 queued offline/i)).toBeInTheDocument();
  });
});
