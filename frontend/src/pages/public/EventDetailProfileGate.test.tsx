import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearSession, saveSession } from '../../lib/storage';
import type { EventView, UserView } from '../../types/api';
import { EventDetailPage } from './EventDetailPage';

const USER: UserView = {
  id: 'user-1',
  email: 'attendee@example.com',
  name: 'Nguyễn An',
  role: 'user',
  status: 'active',
  email_verified: true,
  created_at: '2026-11-01T00:00:00Z',
};

const EVENT = {
  id: 'ev-1',
  title: 'Rust Summit Hanoi',
  description: 'Mô tả',
  status: 'published',
  starts_at: '2026-12-20T02:00:00Z',
  ends_at: '2026-12-20T09:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Hội trường A', venue_address: 'Hà Nội' },
  capacity: 50,
  registered_count: 10,
  seats_remaining: 40,
  registration_closes_at: '2026-12-19T16:59:00Z',
  cancellation_deadline: '2026-12-19T16:59:00Z',
  registration_window: {
    closes_at: '2026-12-19T16:59:00Z',
    is_open: true,
    waitlist_available: false,
  },
  speaker_application_window: { enabled: false, closes_at: null, is_open: false },
  speaker_materials_closes_at: null,
  max_speakers: null,
  approved_speaker_count: 0,
  banner_version: '0',
  banner: null,
  published_at: '2026-11-05T00:00:00Z',
  cancelled_at: null,
  cancellation_reason: null,
  created_at: '2026-11-01T00:00:00Z',
  updated_at: '2026-11-17T08:00:00Z',
  viewer: {
    participation: null,
    can_manage: false,
    can_register_as_attendee: true,
    can_join_waitlist: false,
  },
} as unknown as EventView;

describe('EventDetailPage profile gate', () => {
  beforeEach(() => {
    clearSession();
    vi.restoreAllMocks();
  });
  afterEach(() => {
    cleanup();
    clearSession();
  });

  it('sends the viewer to the profile page when applying answers 409 profile_incomplete', async () => {
    saveSession('user-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(USER), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(EVENT), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations') && method === 'GET') {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1/registrations' && method === 'POST') {
        return new Response(
          JSON.stringify({
            error: 'profile_incomplete',
            description: 'Vui lòng hoàn thiện hồ sơ cá nhân trước khi đăng ký.',
            errors: { missing_fields: ['occupation_status', 'linkedin_url'] },
          }),
          { status: 409 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
            <Route path="/me/profile" element={<div>Trang hồ sơ</div>} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    fireEvent.click(await screen.findByRole('button', { name: 'Đăng ký tham dự' }));
    fireEvent.change(await screen.findByLabelText(/Lý do tham gia sự kiện/i), {
      target: { value: 'Tôi muốn học hỏi sâu hơn về Rust và async runtime.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Gửi đơn đăng ký' }));

    expect(await screen.findByText('Trang hồ sơ')).toBeInTheDocument();
  });
});
