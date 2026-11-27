import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import * as calendarIcs from '../../lib/calendarIcs';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventView, UserView } from '../../types/api';
import { EventDetailPage } from './EventDetailPage';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'attendee@example.com',
    name: 'Nguyễn An',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
    has_password: true,
    mfa_enabled: false,
    mfa_enabled_at: null,
    headline: null,
    default_speaker_bio: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
    profile: {
      occupation_status: null,
      school_name: null,
      cloud_experience_band: null,
      job_title: null,
      company_name: null,
      linkedin_url: null,
      facebook_url: null,
      complete: false,
      missing_fields: [],
    },
    ...overrides,
  };
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'Rust Summit Hanoi',
    description: '# Tổng quan\nNội dung **Markdown** và <script>alert(1)</script>',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2026-12-20T02:00:00Z',
    ends_at: '2026-12-20T09:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'hybrid',
      venue_name: 'Hội trường A',
      venue_address: 'Hà Nội',
      online_url: 'https://meet.example.com/rust-hanoi',
    },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_opens_at: null,
    registration_closes_at: '2026-12-19T16:59:00Z',
    registration_window: {
      opens_at: null,
      closes_at: '2026-12-19T16:59:00Z',
      is_open: true,
    },
    speaker_application_window: {
      enabled: true,
      closes_at: '2026-12-10T16:59:00Z',
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 1,
    banner_version: '1',
    banner: {
      id: 'ban-1',
      url: '/api/v1/events/ev-1/banner/ban-1',
      content_type: 'image/webp',
      width: 1280,
      height: 720,
      size_bytes: 98_000,
      updated_at: '2026-11-17T08:00:00Z',
    },
    published_at: '2026-11-05T00:00:00Z',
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
    intake_questions: [],
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-17T08:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    },
    ...overrides,
  };
}

describe('EventDetailPage characterization suite', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it('renders hero banner + SafeMarkdown overview, hides online_url for non-confirmed viewers, switches tabs, and triggers .ics download', async () => {
    setCsrfToken('csrf-user');
    const ev = makeEvent();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(ev), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                submission_id: 'sub-1',
                topic_title: 'Async Rust Internals',
                topic_description: 'Trình bày **Tokio** và epoll.',
                tags: ['rust'],
                estimated_duration_minutes: 45,
                session_starts_at: null,
                session_ends_at: null,
                session_room: null,
                speaker: { id: 'spk-1', name: 'Diễn giả A', bio: null },
                shared_slide: null,
              },
            ],
            meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const icsSpy = vi.spyOn(calendarIcs, 'downloadEventIcs').mockResolvedValue();

    const { container } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(await screen.findByRole('heading', { level: 1, name: 'Rust Summit Hanoi' })).toBeInTheDocument();

    // Banner is decorative and lazy-loaded above the event title.
    const bannerImg = container.querySelector('img[src="/api/v1/events/ev-1/banner/ban-1"]');
    expect(bannerImg).toHaveAttribute('loading', 'lazy');
    expect(bannerImg).toHaveAttribute('alt', '');

    // SafeMarkdown renders description and escapes <script>
    expect(screen.getByRole('heading', { level: 3, name: 'Tổng quan' })).toBeInTheDocument();
    expect(container.querySelector('script')).toBeNull();
    expect(screen.getByText(/<script>alert\(1\)<\/script>/)).toBeInTheDocument();

    // online_url hidden because viewer is neither admin nor confirmed attendee/speaker
    expect(screen.queryByRole('link', { name: /Online event link/i })).toBeNull();

    // Download .ics calendar button triggers downloadEventIcs
    fireEvent.click(screen.getByRole('button', { name: /Add to calendar/ }));
    await waitFor(() => {
      expect(icsSpy).toHaveBeenCalledWith('ev-1', expect.any(AbortSignal));
    });

    // Program content is visible in the decision-first detail flow.
    expect(await screen.findByText('Async Rust Internals')).toBeInTheDocument();
    // The public agenda shows time and title only; talk descriptions stay off the list.
    expect(screen.queryByText('Tokio')).not.toBeInTheDocument();
  });

  it('accepts an attendee application at target capacity and keeps it independent from approval', async () => {
    setCsrfToken('csrf-user');
    let currentEvent = makeEvent();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(currentEvent), { status: 200 });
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
        currentEvent = makeEvent({
          capacity: 10,
          registered_count: 10,
          seats_remaining: 0,
          viewer: {
            can_manage: false,
            staff_role: null,
            self_service_restricted: false,
            restriction: null,
            participation: null,
            attendee_participation: {
              type: 'attendee',
              status: 'pending',
              effective_status: 'pending',
              registration_id: 'reg-1',
              submission_id: null,
              participation_id: 'part-1',
              checked_in: false,
            },
            speaker_participation: null,
            co_speaker_participation: null,
          },
        });
        return new Response(
          JSON.stringify({
            id: 'reg-1',
            status: 'pending',
            effective_status: 'pending',
          }),
          { status: 201 },
        );
      }
      if (url === '/api/v1/me/registrations/reg-1/cancel' && method === 'POST') {
        currentEvent = makeEvent({
          viewer: { participation: null, attendee_participation: null, speaker_participation: null, co_speaker_participation: null, self_service_restricted: false, restriction: null, can_manage: false, staff_role: null },
        });
        return new Response(
          JSON.stringify({ id: 'reg-1', status: 'cancelled', registered_at: null }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const applyBtn = (await screen.findAllByRole('button', { name: 'Register to attend' }))[0];
    fireEvent.click(applyBtn);

    const reasonInput = await screen.findByLabelText(/Reason for attending/i);
    expect(reasonInput).toHaveFocus();
    fireEvent.change(reasonInput, {
      target: { value: 'Tôi muốn học hỏi sâu hơn về Rust và async runtime.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    expect(await screen.findByText('Application submitted for admin review.')).toBeInTheDocument();
    expect(screen.getByText(/does not reserve a seat or provide a ticket/i)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Online event link/i })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Withdraw application' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Confirm withdrawal' }));
    expect(await screen.findByText('Registration application withdrawn.')).toBeInTheDocument();
  });
});
