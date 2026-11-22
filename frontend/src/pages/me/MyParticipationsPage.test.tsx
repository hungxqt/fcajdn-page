import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearSession, saveSession } from '../../lib/storage';
import type { RegistrationView, SpeakerSubmissionView } from '../../types/api';
import { MyParticipationsPage } from './MyParticipationsPage';

function SearchEcho() {
  const loc = useLocation();
  return <div data-testid="search-echo">{loc.search}</div>;
}

function makeRegistration(overrides: Partial<RegistrationView> = {}): RegistrationView {
  return {
    id: 'reg-1',
    status: 'registered',
    effective_status: 'registered',
    applied_at: '2026-11-01T08:00:00Z',
    registered_at: '2026-11-02T09:00:00Z',
    cancelled_at: null,
    can_cancel_until: '2027-06-01T00:00:00Z',
    waitlist_position: null,
    application: null,
    event: {
      id: 'ev-reg-1',
      title: 'Hội thảo Tokio Async',
      status: 'published',
      starts_at: '2027-06-10T02:00:00Z',
      ends_at: '2027-06-10T05:00:00Z',
    },
    ...overrides,
  };
}

function makeSubmission(overrides: Partial<SpeakerSubmissionView> = {}): SpeakerSubmissionView {
  return {
    id: 'sub-1',
    participation_id: 'part-spk-1',
    event: {
      id: 'ev-spk-1',
      title: 'SeaORM Summit',
      status: 'published',
      starts_at: '2027-07-01T02:00:00Z',
      ends_at: '2027-07-01T06:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
    },
    topic_title: 'Tối ưu câu truy vấn PostgreSQL',
    topic_description: 'Nội dung chia sẻ.',
    speaker_bio: 'Kỹ sư backend.',
    tags: ['rust', 'postgres'],
    estimated_duration_minutes: 40,
    notes_to_admin: null,
    status: 'approved',
    effective_status: 'approved',
    review_note: null,
    can_edit: false,
    can_manage_files: true,
    file: null,
    session_starts_at: null,
    session_ends_at: null,
    session_room: null,
    display_order: 0,
    speaker_share_slides: false,
    admin_share_slides_approved: false,
    slides_shared_publicly: false,
    attendee_fallback: {
      requested: false,
      reason: null,
      intent_status: null,
      effective_status: null,
      outcome_reason: null,
      requested_at: null,
      resolved_at: null,
      activated_registration_id: null,
      activated_participation_status: null,
    },
    submitted_at: '2026-11-03T10:00:00Z',
    reviewed_at: '2026-11-04T11:00:00Z',
    updated_at: '2026-11-04T11:00:00Z',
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

describe('MyParticipationsPage characterization suite', () => {
  beforeEach(() => {
    saveSession('user-jwt', 3600);
  });

  afterEach(() => {
    cleanup();
    clearSession();
    vi.restoreAllMocks();
  });

  it('switches ?tab=registrations and ?tab=submissions, preserves ticket links, and resets filters cleanly', async () => {
    const regs = [makeRegistration()];
    const subs = [makeSubmission()];
    const subRequests: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/me/registrations')) {
        const filtered = url.includes('status=rejected') ? [] : regs;
        return jsonResponse({
          data: filtered,
          meta: { page: 1, page_size: 20, total_items: filtered.length, total_pages: 1 },
        });
      }
      if (url.includes('/api/v1/me/speaker-submissions')) {
        subRequests.push(url);
        const filtered = url.includes('event_id=ev-missing') ? [] : subs;
        return jsonResponse({
          data: filtered,
          meta: { page: 1, page_size: 20, total_items: filtered.length, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/me/participations?tab=registrations']}>
        <Routes>
          <Route
            path="/me/participations"
            element={
              <>
                <SearchEcho />
                <MyParticipationsPage />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Hội thảo Tokio Async')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /View ticket/i })).toHaveAttribute(
      'href',
      '/me/participations/reg-1/ticket',
    );
    expect(container.querySelector('[style]')).toBeNull();

    // Filter registrations to empty and click Clear filters
    fireEvent.change(screen.getByLabelText('Filter registration status'), {
      target: { value: 'rejected' },
    });
    expect(
      await screen.findByText('No registrations match these filters'),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByText('Hội thảo Tokio Async')).toBeInTheDocument();

    // Switch to submissions link -> updates ?tab=submissions and renders speaker ticket link.
    const participationNavigation = screen.getByRole('navigation', { name: 'Account' });
    const submissionsLink = within(participationNavigation).getByRole('link', { name: /My proposals/i });
    expect(within(participationNavigation).getByRole('link', { name: /^Registrations$/i })).toHaveAttribute('aria-current', 'page');
    expect(submissionsLink).not.toHaveAttribute('aria-current');
    fireEvent.click(submissionsLink);
    await waitFor(() => {
      expect(screen.getByTestId('search-echo')).toHaveTextContent('tab=submissions');
    });
    expect(within(participationNavigation).getByRole('link', { name: /My proposals/i })).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByText('Tối ưu câu truy vấn PostgreSQL')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /View ticket/i })).toHaveAttribute(
      'href',
      '/me/participations/part-spk-1/ticket',
    );
    expect(subRequests.length).toBeGreaterThanOrEqual(1);
  });

  it('opens CancelRegistrationModal for pending/waitlisted/registered rows and cancels registration', async () => {
    let items: RegistrationView[] = [
      makeRegistration({
        id: 'reg-cancel-1',
        status: 'registered',
      }),
    ];
    let cancelCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/api/v1/me/registrations/reg-cancel-1/cancel') && init?.method === 'POST') {
        cancelCalls += 1;
        items = [
          makeRegistration({
            id: 'reg-cancel-1',
            status: 'cancelled',
            cancelled_at: '2026-11-18T12:00:00Z',
          }),
        ];
        return jsonResponse(items[0]);
      }
      if (url.includes('/api/v1/me/registrations')) {
        return jsonResponse({
          data: items,
          meta: { page: 1, page_size: 20, total_items: items.length, total_pages: 1 },
        });
      }
      if (url.includes('/api/v1/me/speaker-submissions')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/me/participations']}>
        <MyParticipationsPage />
      </MemoryRouter>,
    );

    const cancelTrigger = await screen.findByRole('button', { name: 'Cancel' });
    fireEvent.click(cancelTrigger);

    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Confirm cancellation')).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel registration' }));

    await waitFor(() => {
      expect(cancelCalls).toBe(1);
    });
    expect(await screen.findByText('Registration canceled.')).toBeInTheDocument();
  });
});
