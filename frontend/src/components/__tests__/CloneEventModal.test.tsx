import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { CloneEventModal } from '../admin/CloneEventModal';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventStatus, EventView } from '../../types/api';
import { changeDateTime24 } from '../../test/dateTime24';

function LocationEcho() {
  const loc = useLocation();
  return <div data-testid="current-path">{`${loc.pathname}${loc.search}`}</div>;
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-src-1',
    title: 'Hội thảo Rust Hệ thống',
    description: 'Chi tiết hội thảo Rust.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2026-06-15T02:00:00Z',
    ends_at: '2026-06-15T05:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'hybrid',
      venue_name: 'Hội trường A',
      venue_address: '123 Lê Lợi',
      online_url: 'https://meet.example.com/rust',
    },
    capacity: 120,
    registered_count: 85,
    seats_remaining: 35,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: {
      opens_at: null,
      closes_at: null,
      is_open: true,
    },
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 3,
    banner_version: '0',
    banner: null,
    published_at: '2026-05-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    live_engagement_enabled: true,
    intake_questions: [],
    created_at: '2026-04-01T00:00:00Z',
    updated_at: '2026-05-01T00:00:00Z',
    viewer: null,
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

describe('Finding 9 — CloneEventModal & Admin entry points', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin');
  });

  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('prefills title and starts_at, validates client inputs, and submits API-96 then navigates to edit page', async () => {
    const src = makeEvent();
    let postedBody: Record<string, unknown> | null = null;
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/admin/events/${src.id}/clone`) && init?.method === 'POST') {
        postedBody = JSON.parse(String(init.body)) as Record<string, unknown>;
        return jsonResponse(
          makeEvent({
            id: 'ev-clone-99',
            title: String(postedBody.title),
            status: 'draft',
            registered_count: 0,
            approved_speaker_count: 0,
          }),
          201,
        );
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const onClose = vi.fn();
    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route
            path="/admin/events"
            element={<CloneEventModal open source={src} onClose={onClose} />}
          />
          <Route path="/admin/events/:eventId/edit" element={<LocationEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    const titleInput = screen.getByLabelText(/Copy event name/i) as HTMLInputElement;
    expect(titleInput.value).toBe('Hội thảo Rust Hệ thống (Copy)');
    expect(screen.getByText(/3 hr/i)).toBeInTheDocument();

    const startsInput = screen.getByLabelText(/New start time/i) as HTMLInputElement;
    expect(startsInput.value).not.toBe('');

    const copySponsorsCheckbox = screen.getByLabelText(/Copy event sponsors/i);
    expect(copySponsorsCheckbox).not.toBeChecked();

    // CSP check: zero inline styles
    expect(container.querySelector('[style]')).toBeNull();

    // Validation: invalid ends_at <= starts_at
    const endsInput = screen.getByLabelText(/New end time/i) as HTMLInputElement;
    changeDateTime24(startsInput, '2027-03-10T13:00');
    changeDateTime24(endsInput, '2027-03-10T09:00');
    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));

    expect(
      await screen.findByText(/End time must be after the start time/i),
    ).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();

    // Fix ends_at (clear to preserve original 3h duration) and submit
    changeDateTime24(endsInput, '');
    fireEvent.change(titleInput, { target: { value: 'Hội thảo Rust Hệ thống mùa 2' } });
    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));

    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    expect(postedBody).toMatchObject({
      title: 'Hội thảo Rust Hệ thống mùa 2',
    });
    expect(postedBody).toHaveProperty('starts_at', '2027-03-10T06:00:00.000Z');
    expect(postedBody).not.toHaveProperty('ends_at');
    expect(postedBody).not.toHaveProperty('include_sponsors');
    expect(await screen.findByTestId('current-path')).toHaveTextContent(
      '/admin/events/ev-clone-99/edit',
    );
  });

  it('surfaces backend 400 validation errors without closing modal', async () => {
    const src = makeEvent();
    vi.spyOn(globalThis, 'fetch').mockImplementation(() =>
      jsonResponse(
        {
          error: 'validation_failed',
          description: 'Invalid clone data.',
          errors: {
            starts_at: [{ code: 'invalid_time', message: 'The start time must be in the future.' }],
          },
        },
        400,
      ),
    );

    const onClose = vi.fn();
    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <CloneEventModal open source={src} onClose={onClose} />
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));
    expect(await screen.findAllByText('Select a valid time filter.')).not.toHaveLength(0);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('opens CloneEventModal from the specific event actions on AdminEventsPage', async () => {
    const src = makeEvent({ id: 'ev-row-1', title: 'Sự kiện Nguồn 2026' });
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/events')) {
        return jsonResponse({
          data: [src],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <AdminEventsPage />
      </MemoryRouter>,
    );

    const more = await screen.findByRole('button', { name: /More actions for/ });
    fireEvent.keyDown(more, { key: 'Enter' });
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Duplicate' }));

    expect(await screen.findByRole('dialog', { name: /Duplicate event/i })).toBeInTheDocument();
    expect(
      (screen.getByLabelText(/Copy event name/i) as HTMLInputElement).value,
    ).toBe('Sự kiện Nguồn 2026 (Copy)');
  });

  it.each<EventStatus>(['draft', 'published', 'cancelled', 'completed'])(
    'shows "Duplicate event" on AdminEventDetailPage for %s status',
    async (status) => {
      const ev = makeEvent({ id: `ev-${status}`, status });
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url.endsWith(`/api/v1/events/${ev.id}`) || url.endsWith(`/api/v1/admin/events/${ev.id}`)) {
          return jsonResponse(ev);
        }
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      });

      render(
        <MemoryRouter initialEntries={[`/admin/events/${ev.id}`]}>
          <Routes>
            <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
          </Routes>
        </MemoryRouter>,
      );

      const cloneBtn = await screen.findByRole('button', { name: /Duplicate event/i });
      fireEvent.click(cloneBtn);
      expect(await screen.findByRole('dialog', { name: /Duplicate event/i })).toBeInTheDocument();
    },
  );

  it('defaults "Copy prep checklist (with shifted due dates)" to checked and allows opting out', async () => {
    const src = makeEvent({ id: 'ev-prep-clone' });
    const bodies: Array<Record<string, unknown>> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/admin/events/${src.id}/clone`) && init?.method === 'POST') {
        bodies.push(JSON.parse(String(init.body)) as Record<string, unknown>);
        return jsonResponse(makeEvent({ id: 'ev-prep-cloned-new', status: 'draft' }), 201);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const onClose = vi.fn();
    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route
            path="/admin/events"
            element={<CloneEventModal open source={src} onClose={onClose} />}
          />
          <Route path="/admin/events/:eventId/edit" element={<LocationEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    const checkbox = screen.getByRole('checkbox', {
      name: /Copy prep checklist \(with shifted due dates\)/i,
    });
    expect(checkbox).toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));
    await waitFor(() => expect(bodies).toHaveLength(1));
    expect(bodies[0]).toMatchObject({ include_prep_checklist: true });

    cleanup();
    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route
            path="/admin/events"
            element={<CloneEventModal open source={src} onClose={onClose} />}
          />
          <Route path="/admin/events/:eventId/edit" element={<LocationEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    const checkbox2 = screen.getByRole('checkbox', {
      name: /Copy prep checklist \(with shifted due dates\)/i,
    });
    fireEvent.click(checkbox2);
    expect(checkbox2).not.toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));
    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies[1]).toMatchObject({ include_prep_checklist: false });
  });

  it('sends include_sponsors: true only when "Copy event sponsors" is opted in', async () => {
    const src = makeEvent();
    let postedBody: Record<string, unknown> | null = null;
    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/admin/events/${src.id}/clone`) && init?.method === 'POST') {
        postedBody = JSON.parse(String(init.body)) as Record<string, unknown>;
        return jsonResponse(makeEvent({ id: 'ev-clone-sponsors', status: 'draft' }), 201);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const onClose = vi.fn();
    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route
            path="/admin/events"
            element={<CloneEventModal open source={src} onClose={onClose} />}
          />
          <Route path="/admin/events/:eventId/edit" element={<LocationEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    const checkbox = screen.getByLabelText(/Copy event sponsors/i);
    fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: /Create copy/i }));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    expect(postedBody).toMatchObject({ include_sponsors: true });
  });
});
