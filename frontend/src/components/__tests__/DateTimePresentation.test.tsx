import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { EventRowCard } from '../events/EventRowCard';
import { AdminEventFormPage } from '../../pages/admin/AdminEventFormPage';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { AuthProvider } from '../../context/AuthContext';
import { clearSession } from '../../lib/storage';
import type { EventView } from '../../types/api';

const TECHNICAL_ZONE_LABEL = /Asia\/|America\/|Europe\/|\(GMT|\(UTC|\bUTC\b/;

const event: EventView = {
  id: 'clock-event', title: 'Sự kiện thời gian', description: 'Mô tả sự kiện', status: 'draft',
  starts_at: '2026-12-20T02:00:23.456Z', ends_at: '2026-12-20T04:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh', location: { type: 'in_person', venue_name: 'Hội trường', venue_address: null, online_url: null },
  capacity: 100, registered_count: 0, seats_remaining: 100,
  registration_closes_at: '2026-12-19T17:00:00Z',
  registration_window: { closes_at: '2026-12-19T17:00:00Z', is_open: true, waitlist_available: false },
  cancellation_deadline: '2026-12-19T16:00:00Z',
  speaker_application_window: { enabled: true, is_open: true, closes_at: '2026-12-18T17:00:00Z' },
  speaker_materials_closes_at: '2026-12-19T00:00:00Z', max_speakers: 5, approved_speaker_count: 0,
  banner_version: '0', banner: null,
  published_at: null, cancelled_at: null, cancellation_reason: null,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', viewer: null,
};

afterEach(() => { cleanup(); vi.restoreAllMocks(); clearSession(); });

describe('shared date/time rendering', () => {
  it('shows a Vietnam-time range in an event card and preserves meaningful badges', () => {
    const { container } = render(<MemoryRouter><ul><EventRowCard event={event} /></ul></MemoryRouter>);
    expect(screen.getByText('09:00 AM')).toBeInTheDocument();
    expect(screen.getByText('11:00 AM')).toBeInTheDocument();
    expect(screen.getByText('GMT+7')).toBeInTheDocument();
    expect(screen.getByText('Draft')).toBeInTheDocument();
    expect(container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
  });

  it.each(['UTC', 'Asia/Tokyo', 'America/Los_Angeles'])(
    'renders an event stored in %s at the same Vietnam wall time on card, detail and Admin list', async (zone) => {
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
      expect(await screen.findByText('Sunday, Dec 20, 2026')).toBeInTheDocument();
      expect(detail.container.textContent).toContain('Starts09:00 AMEnds11:00 AM');
      // Deadlines use the same zone: 17:00Z on the 19th is midnight of the 20th in Vietnam.
      expect(screen.getByText('12/20/2026, 12:00 AM')).toBeInTheDocument();
      expect(screen.getByText('12/19/2026, 11:00 PM')).toBeInTheDocument();
      expect(detail.container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
      detail.unmount();

      const admin = render(<MemoryRouter><AdminEventsPage /></MemoryRouter>);
      expect(await screen.findByText(/12\/20\/2026, 09:00 AM . 11:00 AM/)).toBeInTheDocument();
      expect(admin.container.textContent).not.toMatch(TECHNICAL_ZONE_LABEL);
    },
  );
});

describe('Admin event editor keeps instants intact', () => {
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
      expect(input).toHaveValue(zone === 'Asia/Ho_Chi_Minh' ? '2026-12-20T09:00:23.456' : '2026-12-20T03:00:23.456');
      fireEvent.change(screen.getByLabelText('Event time zone'), { target: { value: 'Asia/Tokyo' } });
      expect(input).toHaveValue('2026-12-20T11:00:23.456');
      fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
      await waitFor(() => expect(payload).toBeDefined());
      expect(payload).toMatchObject({
        starts_at: event.starts_at, ends_at: event.ends_at,
        registration_closes_at: event.registration_closes_at, cancellation_deadline: event.cancellation_deadline,
        speaker_application_closes_at: event.speaker_application_window.closes_at,
        speaker_materials_closes_at: event.speaker_materials_closes_at,
        timezone: 'Asia/Tokyo', title: event.title, capacity: event.capacity,
      });
    },
  );

  it('submits an unchanged event with byte-identical timestamps and timezone', async () => {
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
    expect(payload).toMatchObject({
      starts_at: event.starts_at, ends_at: event.ends_at,
      registration_closes_at: event.registration_closes_at, cancellation_deadline: event.cancellation_deadline,
      speaker_application_closes_at: event.speaker_application_window.closes_at,
      speaker_materials_closes_at: event.speaker_materials_closes_at, timezone: event.timezone,
    });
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
    fireEvent.change(await screen.findByLabelText(/Start time/), { target: { value: '2026-12-20T10:00' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(payload).toBeDefined());
    expect(payload).toMatchObject({ starts_at: '2026-12-20T03:00:00.000Z', ends_at: event.ends_at, timezone: event.timezone });
  });
});
