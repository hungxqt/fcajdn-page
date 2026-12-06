import { vi } from 'vitest';
import type {
  EventView,
  RegistrationView,
  SpeakerSubmissionView,
  TicketView,
} from '../types/api';

const HOUR = 3600_000;

export function eventWindow(id: string, startOffsetH: number, durationH = 2) {
  const now = Date.now();
  return {
    id,
    title: `Event ${id}`,
    status: 'published' as const,
    starts_at: new Date(now + startOffsetH * HOUR).toISOString(),
    ends_at: new Date(now + (startOffsetH + durationH) * HOUR).toISOString(),
  };
}

export function registration(
  id: string,
  event: ReturnType<typeof eventWindow>,
  over: Partial<RegistrationView> = {},
): RegistrationView {
  return {
    id,
    status: 'pending',
    effective_status: 'pending',
    applied_at: '2026-11-01T00:00:00Z',
    registered_at: null,
    cancelled_at: null,
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: null,
    reconfirmation_status: 'not_requested',
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    rsvp_reconfirmation_enabled: true,
    reconfirmation_open_at: null,
    reconfirmation_auto_release_deadline_at: null,
    can_reconfirm: false,
    application: { reason: 'I want to learn.', reviewed_at: null, answers: [] },
    event,
    ...over,
  };
}

export function submission(
  id: string,
  event: ReturnType<typeof eventWindow>,
  over: Partial<SpeakerSubmissionView> = {},
): SpeakerSubmissionView {
  return {
    id,
    participation_id: `part-${id}`,
    event: { timezone: 'Asia/Ho_Chi_Minh', ...event },
    topic_title: 'Serverless at scale',
    topic_description: null,
    speaker_bio: null,
    tags: [],
    estimated_duration_minutes: 30,
    notes_to_admin: null,
    status: 'pending',
    effective_status: 'pending',
    review_note: null,
    attendee_application_result: null,
    can_edit: true,
    can_manage_files: false,
    file: null,
    session_starts_at: null,
    session_ends_at: null,
    session_room: null,
    display_order: 0,
    speaker_share_slides: false,
    admin_share_slides_approved: false,
    speaker_allow_public_slides: false,
    admin_public_slides_approved: false,
    slides_shared_publicly: false,
    recording_url: null,
    repo_url: null,
    resources_locked_by_admin: false,
    submitted_at: '2026-11-01T00:00:00Z',
    reviewed_at: null,
    updated_at: '2026-11-01T00:00:00Z',
    ...over,
  };
}

export function ticketFor(
  registrationId: string,
  event: ReturnType<typeof eventWindow>,
  over: Partial<TicketView> = {},
): TicketView {
  return {
    ticket_id: 'ABCD1234EF5678900123',
    qr_payload: 'EH1:ABCD1234EF5678900123',
    participation_id: registrationId,
    participant: { name: 'Member One', type: 'attendee' },
    event: {
      id: event.id,
      title: event.title,
      starts_at: event.starts_at,
      ends_at: event.ends_at,
      timezone: 'Asia/Ho_Chi_Minh',
    },
    issued_at: '2026-11-02T00:00:00Z',
    admission_status: 'eligible',
    blocked_reason: null,
    check_in_opens_at: new Date(Date.parse(event.starts_at) - 2 * HOUR).toISOString(),
    check_in_closes_at: event.ends_at,
    checked_in_at: null,
    ...over,
  };
}

function page<T>(data: T[]) {
  return { data, meta: { page: 1, page_size: 100, total_pages: 1, total_items: data.length } };
}

function json(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

export interface ApiFixture {
  registrations?: RegistrationView[];
  submissions?: SpeakerSubmissionView[];
  /** Ticket per participation id. */
  tickets?: Record<string, TicketView | 'not_issued'>;
  /** Event detail payloads per event id. */
  events?: Record<string, Partial<EventView>>;
}

/** Routes the calls My events makes to canned payloads and records every request. */
export function mockMyEventsApi(fixture: ApiFixture) {
  const calls: Array<{ method: string; path: string }> = [];
  const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = new URL(String(input), 'http://localhost');
    const method = init?.method ?? 'GET';
    calls.push({ method, path: url.pathname });
    if (url.pathname === '/api/v1/me/registrations') return json(page(fixture.registrations ?? []));
    if (url.pathname === '/api/v1/me/speaker-submissions') return json(page(fixture.submissions ?? []));
    const ticket = url.pathname.match(/^\/api\/v1\/me\/participations\/([^/]+)\/ticket$/);
    if (ticket) {
      const found = fixture.tickets?.[decodeURIComponent(ticket[1])];
      if (found === 'not_issued') return json({ error: 'ticket_not_issued', message: 'Ticket not issued' }, 409);
      return found ? json(found) : json({ error: 'not_found', message: 'Not found' }, 404);
    }
    const cancel = url.pathname.match(/^\/api\/v1\/me\/registrations\/([^/]+)\/cancel$/);
    if (cancel && method === 'POST') {
      const row = fixture.registrations?.find((item) => item.id === decodeURIComponent(cancel[1]));
      if (!row) return json({ error: 'not_found', message: 'Not found' }, 404);
      const closed: RegistrationView = {
        ...row,
        status: 'cancelled',
        effective_status: 'cancelled',
        cancelled_at: new Date().toISOString(),
      };
      fixture.registrations = fixture.registrations?.map((item) => (item.id === row.id ? closed : item));
      return json(closed);
    }
    const eventDetail = url.pathname.match(/^\/api\/v1\/events\/([^/]+)$/);
    if (eventDetail) {
      const id = decodeURIComponent(eventDetail[1]);
      return json({
        id,
        title: `Event ${id}`,
        description: '',
        status: 'published',
        location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
        viewer: null,
        ...fixture.events?.[id],
      });
    }
    return json({ error: 'not_found', message: `Unexpected ${method} ${url.pathname}` }, 404);
  });
  return { spy, calls };
}
