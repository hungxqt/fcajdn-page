import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { CloneEventModal } from '../admin/CloneEventModal';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { clearSession, saveSession } from '../../lib/storage';
import type { EventStatus, EventView } from '../../types/api';

function LocationEcho() {
  const loc = useLocation();
  return <div data-testid="current-path">{`${loc.pathname}${loc.search}`}</div>;
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-src-1',
    title: 'Hội thảo Rust Hệ thống',
    description: 'Chi tiết hội thảo Rust.',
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
    registration_closes_at: null,
    registration_window: { is_open: true, closes_at: null, waitlist_available: false },
    cancellation_deadline: null,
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
    saveSession('admin-token', 3600);
  });

  afterEach(() => {
    clearSession();
    vi.restoreAllMocks();
  });

  it('prefills title and starts_at, validates client inputs, and submits API-91 then navigates to edit page', async () => {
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

    const titleInput = screen.getByLabelText(/Tên sự kiện bản sao/i) as HTMLInputElement;
    expect(titleInput.value).toBe('Hội thảo Rust Hệ thống (Bản sao)');
    expect(screen.getByText(/3 giờ/i)).toBeInTheDocument();

    const startsInput = screen.getByLabelText(/Thời gian bắt đầu mới/i) as HTMLInputElement;
    expect(startsInput.value).not.toBe('');

    // CSP check: zero inline styles
    expect(container.querySelector('[style]')).toBeNull();

    // Validation: invalid ends_at <= starts_at
    const endsInput = screen.getByLabelText(/Thời gian kết thúc mới/i) as HTMLInputElement;
    fireEvent.change(startsInput, { target: { value: '2027-03-10T10:00' } });
    fireEvent.change(endsInput, { target: { value: '2027-03-10T09:00' } });
    fireEvent.click(screen.getByRole('button', { name: /Tạo bản sao/i }));

    expect(
      await screen.findByText(/Thời gian kết thúc phải sau thời gian bắt đầu/i),
    ).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();

    // Fix ends_at (clear to preserve original 3h duration) and submit
    fireEvent.change(endsInput, { target: { value: '' } });
    fireEvent.change(titleInput, { target: { value: 'Hội thảo Rust Hệ thống mùa 2' } });
    fireEvent.click(screen.getByRole('button', { name: /Tạo bản sao/i }));

    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    expect(postedBody).toMatchObject({
      title: 'Hội thảo Rust Hệ thống mùa 2',
    });
    expect(typeof postedBody?.['starts_at']).toBe('string');
    await waitFor(() => {
      expect(screen.getByTestId('current-path')).toHaveTextContent(
        '/admin/events/ev-clone-99/edit',
      );
    });
  });

  it('surfaces backend 400 validation errors without closing modal', async () => {
    const src = makeEvent();
    vi.spyOn(globalThis, 'fetch').mockImplementation(() =>
      jsonResponse(
        {
          error: 'validation_failed',
          description: 'Dữ liệu nhân bản không hợp lệ.',
          errors: {
            starts_at: [{ code: 'invalid_time', message: 'Thời gian bắt đầu phải ở tương lai.' }],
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

    fireEvent.click(screen.getByRole('button', { name: /Tạo bản sao/i }));
    expect(
      await screen.findByText('Thời gian bắt đầu phải ở tương lai.'),
    ).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('opens CloneEventModal from "Nhân bản" button on AdminEventsPage', async () => {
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

    const cloneBtn = await screen.findByRole('button', { name: /Nhân bản/i });
    fireEvent.click(cloneBtn);

    expect(await screen.findByRole('dialog', { name: /Nhân bản sự kiện/i })).toBeInTheDocument();
    expect(
      (screen.getByLabelText(/Tên sự kiện bản sao/i) as HTMLInputElement).value,
    ).toBe('Sự kiện Nguồn 2026 (Bản sao)');
  });

  it.each<EventStatus>(['draft', 'published', 'cancelled', 'completed'])(
    'shows "Nhân bản sự kiện" on AdminEventDetailPage for %s status',
    async (status) => {
      const ev = makeEvent({ id: `ev-${status}`, status });
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url.endsWith(`/api/v1/events/${ev.id}`)) {
          return jsonResponse(ev);
        }
        if (url.includes('/capacity')) {
          return jsonResponse({
            event_id: ev.id,
            event_status: status,
            is_expired: false,
            base_capacity: 120,
            venue_capacity_limit: null,
            effective_venue_limit: 120,
            general_registered_count: 0,
            general_seats_remaining: 120,
            eligible_general_pending_count: 0,
            open_general_review_slots: 120,
            over_staged_general_pending_count: 0,
            targeted_pending_count: 0,
            allocated_extra_count: 0,
            active_allocated_extra_count: 0,
            consumed_extra_count: 0,
            expired_extra_count: 0,
            released_extra_count: 0,
            active_extra_capacity: 0,
            effective_capacity: 120,
            total_registered_count: 0,
            eligible_waitlist_count: 0,
            stalled_pending_count: 0,
            oldest_pending_age_seconds: null,
            pending_review_threshold_hours: 24,
            auto_promoted_count: 0,
            recent_audits: [],
          });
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

      const cloneBtn = await screen.findByRole('button', { name: /Nhân bản sự kiện/i });
      fireEvent.click(cloneBtn);
      expect(await screen.findByRole('dialog', { name: /Nhân bản sự kiện/i })).toBeInTheDocument();
    },
  );
});
