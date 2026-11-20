import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearSession, saveSession } from '../../lib/storage';
import type { ProfileView, UserView } from '../../types/api';
import { ProfilePage } from './ProfilePage';

const EMPTY_PROFILE: ProfileView = {
  occupation_status: null,
  school_name: null,
  cloud_experience_band: null,
  job_title: null,
  company_name: null,
  linkedin_url: null,
  facebook_url: null,
  complete: false,
  missing_fields: ['occupation_status', 'cloud_experience_band', 'linkedin_url', 'facebook_url'],
};

function makeUser(profile: ProfileView = EMPTY_PROFILE): UserView {
  return {
    id: 'user-1',
    email: 'an@example.com',
    name: 'Nguyễn An',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    profile,
  };
}

function renderPage(initial: string) {
  return render(
    <AuthProvider>
      <MemoryRouter initialEntries={[initial]}>
        <Routes>
          <Route path="/me/profile" element={<ProfilePage />} />
          <Route path="/events/:eventId" element={<div>Trang sự kiện</div>} />
        </Routes>
      </MemoryRouter>
    </AuthProvider>,
  );
}

describe('ProfilePage', () => {
  beforeEach(() => {
    clearSession();
    saveSession('user-jwt', 3600);
    vi.restoreAllMocks();
  });
  afterEach(() => {
    cleanup();
    clearSession();
  });

  it('validates locally, saves through PATCH /me, and returns to the page that asked for it', async () => {
    const patches: unknown[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me' && (init?.method ?? 'GET') === 'GET') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/me' && init?.method === 'PATCH') {
        patches.push(JSON.parse(String(init.body)));
        return new Response(
          JSON.stringify(
            makeUser({
              ...EMPTY_PROFILE,
              occupation_status: 'student',
              school_name: 'ĐH Bách Khoa',
              cloud_experience_band: 'lt_1',
              linkedin_url: 'https://www.linkedin.com/in/an',
              facebook_url: 'https://www.facebook.com/an',
              complete: true,
              missing_fields: [],
            }),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    renderPage('/me/profile?incomplete=1&next=%2Fevents%2Fev-1');

    expect(await screen.findByText('Cần hoàn thiện hồ sơ')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Lưu hồ sơ' }));
    expect(await screen.findByText('Vui lòng chọn trạng thái.')).toBeInTheDocument();
    expect(patches).toHaveLength(0);

    fireEvent.change(screen.getByLabelText(/Bạn là/), { target: { value: 'student' } });
    fireEvent.change(await screen.findByLabelText(/Trường đang theo học/), {
      target: { value: 'ĐH Bách Khoa' },
    });
    fireEvent.change(screen.getByLabelText(/Số năm kinh nghiệm cloud/), {
      target: { value: 'lt_1' },
    });
    fireEvent.change(screen.getByLabelText(/Liên kết LinkedIn/), {
      target: { value: 'http://linkedin.com/in/an' },
    });
    fireEvent.change(screen.getByLabelText(/Liên kết Facebook/), {
      target: { value: 'https://www.facebook.com/an' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Lưu hồ sơ' }));
    expect(await screen.findByText('Liên kết phải bắt đầu bằng https://.')).toBeInTheDocument();
    expect(patches).toHaveLength(0);

    fireEvent.change(screen.getByLabelText(/Liên kết LinkedIn/), {
      target: { value: 'https://www.linkedin.com/in/an' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Lưu hồ sơ' }));

    expect(await screen.findByText('Trang sự kiện')).toBeInTheDocument();
    expect(patches).toEqual([
      {
        occupation_status: 'student',
        school_name: 'ĐH Bách Khoa',
        cloud_experience_band: 'lt_1',
        job_title: '',
        company_name: '',
        linkedin_url: 'https://www.linkedin.com/in/an',
        facebook_url: 'https://www.facebook.com/an',
      },
    ]);
  });

  it('shows server field errors, ignores an unsafe next, and has no inline styles', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me' && (init?.method ?? 'GET') === 'GET') {
        return new Response(
          JSON.stringify(
            makeUser({
              ...EMPTY_PROFILE,
              occupation_status: 'working',
              job_title: 'SRE',
              cloud_experience_band: '3_5',
              linkedin_url: 'https://www.linkedin.com/in/an',
              facebook_url: 'https://www.facebook.com/an',
              complete: true,
              missing_fields: [],
            }),
          ),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me' && init?.method === 'PATCH') {
        return new Response(
          JSON.stringify({
            error: 'validation_failed',
            description: 'Dữ liệu không hợp lệ.',
            errors: { job_title: [{ code: 'too_long', message: 'Tối đa 200 ký tự.' }] },
          }),
          { status: 400 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = renderPage('/me/profile?next=https%3A%2F%2Fevil.test');

    expect(await screen.findByDisplayValue('SRE')).toBeInTheDocument();
    expect(screen.queryByText('Cần hoàn thiện hồ sơ')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Lưu hồ sơ' }));

    expect((await screen.findAllByText('Tối đa 200 ký tự.')).length).toBeGreaterThan(0);
    await waitFor(() => expect(screen.queryByText('Trang sự kiện')).toBeNull());
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });
});
