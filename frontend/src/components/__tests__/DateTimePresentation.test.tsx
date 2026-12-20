import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminEventAgendaTab } from '../admin/AdminEventAgendaTab';
import { EventRowCard } from '../events/EventRowCard';
import { AdminEventFormPage } from '../../pages/admin/AdminEventFormPage';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminEventView, EventView } from '../../types/api';
import { changeDateTime24, dateTime24Value } from '../../test/dateTime24';

const TECHNICAL_ZONE_LABEL = /Asia\/|America\/|Europe\/|\(GMT|\(UTC|\bUTC\b/;

const event: EventView = {
  id: 'clock-event', title: 'Sự kiện thời gian', description: 'Mô tả sự kiện', selection_criteria_note: null, status: 'draft',
  starts_at: '2026-12-20T02:00:23.456Z', ends_at: '2026-12-20T04:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh', location: { type: 'in_person', venue_name: 'Hội trường', venue_address: null, online_url: null },
  capacity: 100, registered_count: 0, seats_remaining: 100,
  registration_opens_at: null, registration_closes_at: '2026-12-19T17:00:00Z',
  registration_window: { opens_at: null, closes_at: '2026-12-19T17:00:00Z', is_open: true },
  speaker_application_window: { enabled: true, is_open: true, closes_at: '2026-12-18T17:00:00Z' },
  speaker_materials_closes_at: '2026-12-19T00:00:00Z', max_speakers: 5, approved_speaker_count: 0,
  banner_version: '0', banner: null,
  published_at: null, cancelled_at: null, cancellation_reason: null,
  has_recap: false, has_recording: false, recap_markdown: null, recording_url: null,
  series: null, topic_tags: [], qa_enabled: true, qa_require_check_in: false,
  networking_directory_enabled: true,
  live_engagement_enabled: true,
  intake_questions: [],
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', viewer: null,
};

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); clearCsrfToken(); });

// The fixtures use fixed December 2026 dates: freeze Date before their deadlines (2026-12-19).
const FIXTURE_NOW = new Date('2026-12-15T00:00:00Z');

describe('shared date/time rendering', () => {
  it('shows a Vietnam-time range in an event card and preserves meaningful badges', () => {
    vi.setSystemTime(FIXTURE_NOW);
    const { container } = render(<MemoryRouter><ul><EventRowCard event={event} /></ul></MemoryRouter>);
    expect(screen.getByText('09:00 AM')).toBeInTheDocument();
    expect(screen.getByText('11:00 AM')).toBeInTheDocument();
    expect(screen.getByText('GMT+7')).toBeInTheDocument();
    expect(screen.getByText('Draft')).toBeInTheDocument();
    expect(container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
  });

  it.each(['UTC', 'Asia/Tokyo', 'America/Los_Angeles'])(
    'renders an event stored in %s at the same Vietnam wall time on card, detail and Admin list', async (zone) => {
      vi.setSystemTime(FIXTURE_NOW);
      const stored = { ...event, status: 'published' as const, timezone: zone };
      vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url === '/api/v1/events/clock-event') return new Response(JSON.stringify(stored), { status: 200 });
        if (url.startsWith('/api/v1/events/clock-event/program')) {
          return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }), { status: 200 });
        }
        if (url.startsWith('/api/v1/admin/events')) {
          return new Response(JSON.stringify({ data: [stored], meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 } }), { status: 200 });
        }
        return new Response('{}', { status: 404 });
      });

      const card = render(<MemoryRouter><ul><EventRowCard event={stored} /></ul></MemoryRouter>);
      expect(card.container.textContent).toContain('Starts 09:00 AM');
      expect(card.container.textContent).toContain('Ends 11:00 AM');
      expect(card.container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
      card.unmount();

      const detail = render(
        <MemoryRouter initialEntries={['/events/clock-event']}><AuthProvider><Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes></AuthProvider></MemoryRouter>,
      );
      expect(await screen.findByText('Sunday, December 20, 2026')).toBeInTheDocument();
      expect(screen.getByText('9:00 AM – 11:00 AM (GMT+7)')).toBeInTheDocument();
      // Registration deadlines use the same display zone as event times.
      expect(screen.getByText('Registration closes December 20, 2026 at 12:00 AM')).toBeInTheDocument();
      expect(detail.container.textContent).not.toMatch(/Asia\/|America\/|Europe\/|\bUTC\b/);
      detail.unmount();

      const admin = render(<MemoryRouter><AdminEventsPage /></MemoryRouter>);
      await screen.findByText(event.title);
      expect(admin.container.textContent).toContain('09:00 AM');
      expect(admin.container.textContent).toContain('11:00 AM');
      expect(admin.container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
    },
  );
});

describe('Admin event editor keeps instants intact', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin');
  });

  it.each(['Asia/Ho_Chi_Minh', 'Europe/Paris'])(
    'retains all API instants when editing and changing the event zone from %s', async (zone) => {
      let payload: Record<string, unknown> | undefined;
      vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
        if (init?.method === 'PATCH') payload = JSON.parse(String(init.body));
        return new Response(JSON.stringify({ ...event, timezone: zone }), { status: 200 });
      });
      render(<MemoryRouter initialEntries={['/admin/events/clock-event/edit']}><Routes>
        <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
        <Route path="/admin/events/:eventId" element={<div>Saved</div>} />
      </Routes></MemoryRouter>);
      const input = await screen.findByLabelText(/Start time/);
      expect(dateTime24Value(input)).toBe(zone === 'Asia/Ho_Chi_Minh' ? '2026-12-20T09:00' : '2026-12-20T03:00');
      fireEvent.change(screen.getByLabelText('Event time zone'), { target: { value: 'Asia/Tokyo' } });
      expect(dateTime24Value(input)).toBe('2026-12-20T11:00');
      fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
      await waitFor(() => expect(payload).toBeDefined());
      // The new zone travels with the start and end it was reviewed with, byte for byte; the edit
      // sends only what changed, so untouched deadlines are not resent at all.
      expect(payload).toMatchObject({ starts_at: event.starts_at, ends_at: event.ends_at, timezone: 'Asia/Tokyo' });
      for (const untouched of ['registration_opens_at', 'registration_closes_at', 'speaker_application_closes_at', 'speaker_materials_closes_at', 'title', 'capacity']) {
        expect(payload).not.toHaveProperty(untouched);
      }
    },
  );

  it('leaves every timestamp and the zone out of an unchanged save', async () => {
    let payload: Record<string, unknown> | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'PATCH') payload = JSON.parse(String(init.body));
      return new Response(JSON.stringify(event), { status: 200 });
    });
    render(<MemoryRouter initialEntries={['/admin/events/clock-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
      <Route path="/admin/events/:eventId" element={<div>Saved</div>} />
    </Routes></MemoryRouter>);
    await screen.findByLabelText(/Start time/);
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(payload).toBeDefined());
    for (const field of ['starts_at', 'ends_at', 'registration_opens_at', 'registration_closes_at', 'speaker_application_closes_at', 'speaker_materials_closes_at', 'timezone']) {
      expect(payload).not.toHaveProperty(field);
    }
  });

  it('submits a newly edited time in the selected zone, keeping other timestamps intact', async () => {
    let payload: Record<string, unknown> | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'PATCH') payload = JSON.parse(String(init.body));
      return new Response(JSON.stringify(event), { status: 200 });
    });
    render(<MemoryRouter initialEntries={['/admin/events/clock-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
      <Route path="/admin/events/:eventId" element={<div>Saved</div>} />
    </Routes></MemoryRouter>);
    changeDateTime24(await screen.findByLabelText(/Start time/), '2026-12-20T10:00');
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(payload).toBeDefined());
    expect(payload).toMatchObject({ starts_at: '2026-12-20T03:00:00.000Z', timezone: event.timezone });
    expect(payload).not.toHaveProperty('ends_at');
  });
});

it('saves agenda times entered with AM and PM as UTC instants', async () => {
  setCsrfToken('csrf-admin');
  let payload: { items: unknown[] } | undefined;
  const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
    if (init?.method === 'PUT') payload = JSON.parse(String(init.body));
    return Response.json({ data: [] });
  });
  const adminEvent: AdminEventView = {
    ...event,
    venue_capacity_limit: event.capacity,
    stale_pending_count: 0,
    pending_application_count: 0,
    finalized_at: null,
    rsvp_reconfirmation_enabled: true,
    rsvp_reconfirmation_lead_hours: 48,
    rsvp_reconfirmation_auto_release_enabled: false,
    rsvp_reconfirmation_deadline_hours: null,
    rsvp_reconfirmation_sent_at: null,
  };
  render(<AdminEventAgendaTab event={adminEvent} />);
  await screen.findByText('No agenda items yet.');
  fireEvent.click(screen.getByRole('button', { name: 'Add item' }));
  fireEvent.change(screen.getByLabelText('Title', { exact: false }), { target: { value: 'Clock session' } });
  changeDateTime24(screen.getByLabelText(/Start time/), '2026-12-20T00:15');
  changeDateTime24(screen.getByLabelText(/End time/), '2026-12-20T13:45');
  fireEvent.click(screen.getByRole('button', { name: 'Save agenda' }));

  expect(await screen.findByText('Agenda saved.')).toBeInTheDocument();
  expect(fetchSpy).toHaveBeenCalledWith('/api/v1/admin/events/clock-event/agenda', expect.objectContaining({ method: 'PUT' }));
  expect(payload?.items).toMatchObject([{
    title: 'Clock session',
    starts_at: '2026-12-19T17:15:00.000Z',
    ends_at: '2026-12-20T06:45:00.000Z',
  }]);
});
