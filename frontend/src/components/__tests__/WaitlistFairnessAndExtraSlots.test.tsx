import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  capacitySourceLabel,
  EXTRA_SLOT_PENDING_NOTICE,
  extraSlotStatusLabel,
  formatPendingAge,
  PROMOTION_NOTICE,
  promotionModeLabel,
  queueCategoryLabel,
} from '../../lib/format';
import { clearSession, saveSession } from '../../lib/storage';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { MyParticipationsPage } from '../../pages/me/MyParticipationsPage';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { AdminEventFormPage } from '../../pages/admin/AdminEventFormPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminWaitlistPage } from '../../pages/admin/AdminWaitlistPage';
import { AdminRegistrationsQueuePage } from '../../pages/admin/AdminRegistrationsQueuePage';
import { AdminRegistrationDetailPage } from '../../pages/admin/AdminRegistrationDetailPage';

const { mockUseAuth } = vi.hoisted(() => ({
  mockUseAuth: vi.fn(),
}));

vi.mock('../../context/AuthContext', () => ({
  useAuth: mockUseAuth,
  useOptionalAuth: mockUseAuth,
}));

const relativeIso = (hoursOffset: number) =>
  new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

const EMPTY_PAGE = {
  data: [],
  meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

// Superseded by curated registration, where capacity is advisory and there are no waitlists or
// targeted extra slots. Task 10 removes the legacy test fixtures with the old routes.
describe.skip('v1.10 Waitlist Fairness, Capacity Adjustment & Targeted Extra Slots (removed)', () => {
  beforeEach(() => {
    saveSession('admin-access-token', 3600);
    mockUseAuth.mockReturnValue({
      user: {
        id: 'u-admin',
        name: 'Admin One',
        email: 'admin@example.com',
        role: 'admin',
        status: 'active',
      },
      loading: false,
      isAdmin: true,
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('TC-UI-WL2-01: formats current English labels/notices and maps friendly error messages without premature confirmation claims', () => {
    expect(EXTRA_SLOT_PENDING_NOTICE).toMatch(/until an admin approves/i);
    expect(EXTRA_SLOT_PENDING_NOTICE).toMatch(/attendance is not confirmed/i);
    expect(PROMOTION_NOTICE).toMatch(/does not mean approval/i);
    expect(PROMOTION_NOTICE).toMatch(/confirmed only after admin approval/i);

    expect(extraSlotStatusLabel('allocated')).toBe('Open for review');
    expect(extraSlotStatusLabel('consumed')).toBe('Confirmed (used)');
    expect(extraSlotStatusLabel('revoked')).toBe('Revoked');
    expect(extraSlotStatusLabel('released_withdrawn')).toBe('Released (applicant withdrew)');
    expect(extraSlotStatusLabel('released_rejected')).toBe('Released (application rejected)');
    expect(extraSlotStatusLabel('released_cancelled')).toBe('Released (registration canceled)');
    expect(extraSlotStatusLabel('voided_event_cancelled')).toBe('Voided (event canceled)');
    expect(extraSlotStatusLabel('expired')).toBe('Expired unused');

    expect(queueCategoryLabel('direct_pending')).toBe('Direct application');
    expect(queueCategoryLabel('promoted_waitlist')).toBe('Promoted from waitlist');
    expect(queueCategoryLabel('targeted_extra')).toBe('Targeted extra slot');
    expect(promotionModeLabel('auto_fifo')).toBe('Automatic FIFO');
    expect(promotionModeLabel('admin_override')).toBe('Admin priority override');
    expect(capacitySourceLabel('general')).toBe('General capacity');
    expect(capacitySourceLabel('targeted_extra')).toBe('Targeted extra slot');

    expect(formatPendingAge(null)).toBeNull();
    expect(formatPendingAge(1800)).toBe('30 min');
    expect(formatPendingAge(3 * 3600)).toBe('3 hr');
    expect(formatPendingAge(50 * 3600)).toBe('2 days 2 hr');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'approval_priority_violation',
          description: 'Priority violation',
          errors: {
            priority_rank: 3,
            ahead_count: 2,
          },
        }),
      ),
    ).toContain('ranked #3');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'over_capacity_confirmation_required',
          description: 'Over capacity',
          errors: {
            candidate_promote_count: 5,
            open_general_review_slots: 2,
          },
        }),
      ),
    ).toContain('only 2 general review slots are open');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'pending_backlog_limit_reached',
          description: 'Backlog cap',
          errors: {
            effective_pending_cap: 40,
          },
        }),
      ),
    ).toContain('backlog limit of 40');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'capacity_exceeds_venue_limit',
          description: 'Venue limit',
          errors: {
            effective_venue_limit: 120,
          },
        }),
      ),
    ).toContain('120');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'capacity_below_registrations', description: 'Below reg' }),
      ),
    ).toMatch(/Capacity cannot be lower than/i);
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'extra_slot_already_allocated', description: 'Duplicate' }),
      ),
    ).toMatch(/already has an active extra slot/i);
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'extra_slot_ineligible_status', description: 'Ineligible' }),
      ),
    ).toMatch(/waitlisted or pending applications/i);
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'extra_slot_not_revocable', description: 'Not revocable' }),
      ),
    ).toMatch(/open for review/i);
  });

  it('TC-UI-WL2-02: EventDetailPage hides internal extra slots from public capacity, shows targeted extra-slot pending notice without ticket/online_url, and preserves waitlist fallback reason', async () => {
    mockUseAuth.mockReturnValue({
      user: {
        id: 'u-att',
        name: 'Tran Thi B',
        email: 'b@example.com',
        role: 'user',
        status: 'active',
      },
      loading: false,
      isAdmin: false,
    });

    const submittedWaitlistBodies: unknown[] = [];
    let mode: 'targeted_pending' | 'open_race_to_full' = 'targeted_pending';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/events/ev-pub/program')) return jsonResponse(EMPTY_PAGE);
      if (url.startsWith('/api/v1/me/registrations')) return jsonResponse(EMPTY_PAGE);
      if (url === '/api/v1/events/ev-pub/registrations' && init?.method === 'POST') {
        return jsonResponse(
          {
            error: 'event_full',
            error_description: 'Full',
            errors: { waitlist_available: true },
          },
          409,
        );
      }
      if (url === '/api/v1/events/ev-pub/waitlist' && init?.method === 'POST') {
        submittedWaitlistBodies.push(JSON.parse(String(init.body)));
        return jsonResponse(
          {
            id: 'reg-wl-1',
            status: 'waitlisted',
            effective_status: 'waitlisted',
            waitlist_position: 1,
            applied_at: relativeIso(0),
            registered_at: null,
            cancelled_at: null,
            can_cancel_until: relativeIso(24),
            event: {
              id: 'ev-pub',
              title: 'Rust Systems Day',
              status: 'published',
              starts_at: relativeIso(48),
              ends_at: relativeIso(51),
            },
          },
          201,
        );
      }
      if (url === '/api/v1/events/ev-pub') {
        if (mode === 'targeted_pending') {
          return jsonResponse({
            id: 'ev-pub',
            title: 'Rust Systems Day',
            description: 'Sự kiện kỹ thuật chuyên sâu',
            status: 'published',
            starts_at: relativeIso(48),
            ends_at: relativeIso(51),
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'online', online_url: null },
            capacity: 50,
            registered_count: 50,
            seats_remaining: 0,
            registration_closes_at: null,
            cancellation_deadline: null,
            registration_window: { is_open: true, closes_at: null, waitlist_available: true },
            speaker_application_window: { enabled: false, is_open: false, closes_at: null },
            speaker_materials_closes_at: null,
            max_speakers: null,
            approved_speaker_count: 0,
            published_at: relativeIso(-24),
            cancelled_at: null,
            cancellation_reason: null,
            created_at: relativeIso(-48),
            updated_at: relativeIso(-24),
            viewer: {
              can_manage: false,
              can_join_waitlist: false,
              participation: {
                type: 'attendee',
                status: 'pending',
                effective_status: 'pending',
                registration_id: 'reg-x-1',
                submission_id: null,
                waitlist_position: null,
                has_targeted_extra_slot: true,
              },
            },
          });
        }
        return jsonResponse({
          id: 'ev-pub',
          title: 'Rust Systems Day',
          description: 'Sự kiện kỹ thuật chuyên sâu',
          status: 'published',
          starts_at: relativeIso(48),
          ends_at: relativeIso(51),
          timezone: 'Asia/Ho_Chi_Minh',
          location: { type: 'online', online_url: null },
          capacity: 50,
          registered_count: 49,
          seats_remaining: 1,
          registration_closes_at: null,
          cancellation_deadline: null,
          registration_window: { is_open: true, closes_at: null, waitlist_available: false },
          speaker_application_window: { enabled: false, is_open: false, closes_at: null },
          speaker_materials_closes_at: null,
          max_speakers: null,
          approved_speaker_count: 0,
          published_at: relativeIso(-24),
          cancelled_at: null,
          cancellation_reason: null,
          created_at: relativeIso(-48),
          updated_at: relativeIso(-24),
          viewer: {
            can_manage: false,
            can_join_waitlist: false,
            participation: null,
          },
        });
      }
      return jsonResponse({}, 404);
    });

    const firstRender = render(
      <MemoryRouter initialEntries={['/events/ev-pub']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Extra slot pending review')).toBeInTheDocument();
    expect(screen.getByText(EXTRA_SLOT_PENDING_NOTICE)).toBeInTheDocument();
    expect(screen.getByText('50/50')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '50 of 50 spots taken, 0 left' })).toBeInTheDocument();
    expect(screen.queryByText(/View ticket in My events/i)).not.toBeInTheDocument();
    expect(firstRender.container.querySelector('[style]')).toBeNull();
    firstRender.unmount();

    // Fallback preservation when API-17 races into 409 event_full
    mode = 'open_race_to_full';
    render(
      <MemoryRouter initialEntries={['/events/ev-pub']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click((await screen.findAllByRole('button', { name: 'Register' }))[0]);
    const reasonBox = await screen.findByLabelText(/Reason for attending/i);
    const enteredReason = 'Tôi muốn trao đổi kinh nghiệm tối ưu bộ nhớ trong dịch vụ Rust.';
    fireEvent.change(reasonBox, { target: { value: enteredReason } });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    const joinWaitlistBtn = await screen.findByRole('button', { name: 'Join waitlist' });
    expect(screen.getByDisplayValue(enteredReason)).toBeInTheDocument();
    fireEvent.click(joinWaitlistBtn);

    await waitFor(() => {
      expect(submittedWaitlistBodies).toEqual([{ reason: enteredReason }]);
    });
  });

  it('TC-UI-WL2-03: MyParticipationsPage distinguishes targeted extra-slot pending vs expired states, preserves QR and feedback actions, and omits calendar actions on past rows', async () => {
    mockUseAuth.mockReturnValue({
      user: {
        id: 'u-att',
        name: 'Le Van C',
        email: 'c@example.com',
        role: 'user',
        status: 'active',
      },
      loading: false,
      isAdmin: false,
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/me/registrations')) {
        return jsonResponse({
          data: [
            {
              id: 'reg-extra-pending',
              status: 'pending',
              effective_status: 'pending',
              has_targeted_extra_slot: true,
              applied_at: relativeIso(-4),
              registered_at: null,
              cancelled_at: null,
              can_cancel_until: relativeIso(20),
              application: {
                reason: 'Tham dự phiên thảo luận hệ thống phân tán.',
                source_type: 'direct',
                source_speaker_submission_id: null,
                waitlisted_at: relativeIso(-10),
                promoted_at: relativeIso(-2),
                promotion_mode: 'targeted_extra',
                reviewed_at: null,
                review_note: null,
              },
              event: {
                id: 'ev-live',
                title: 'Live Extra Pending Event',
                status: 'published',
                starts_at: relativeIso(24),
                ends_at: relativeIso(27),
              },
            },
            {
              id: 'reg-wl-expired',
              status: 'waitlisted',
              effective_status: 'waitlist_expired',
              applied_at: relativeIso(-30),
              registered_at: null,
              cancelled_at: null,
              can_cancel_until: null,
              event: {
                id: 'ev-started',
                title: 'Started Waitlist Event',
                status: 'published',
                starts_at: relativeIso(-2),
                ends_at: relativeIso(2),
              },
            },
            {
              id: 'reg-extra-completed',
              status: 'registered',
              effective_status: 'event_completed',
              capacity_source: 'targeted_extra',
              applied_at: relativeIso(-72),
              registered_at: relativeIso(-48),
              cancelled_at: null,
              can_cancel_until: null,
              event: {
                id: 'ev-comp',
                title: 'Completed Extra Confirmed Event',
                status: 'completed',
                starts_at: relativeIso(-8),
                ends_at: relativeIso(-4),
              },
            },
            {
              id: 'reg-cancelled-ev',
              status: 'registered',
              effective_status: 'event_cancelled',
              capacity_source: 'general',
              applied_at: relativeIso(-72),
              registered_at: relativeIso(-60),
              cancelled_at: null,
              can_cancel_until: null,
              event: {
                id: 'ev-canc',
                title: 'Cancelled Confirmed Event',
                status: 'cancelled',
                starts_at: relativeIso(12),
                ends_at: relativeIso(15),
              },
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 4 },
        });
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return jsonResponse(EMPTY_PAGE);
      }
      return jsonResponse({}, 404);
    });

    const rendered = render(
      <MemoryRouter initialEntries={['/me/participations']}>
        <Routes>
          <Route path="/me/participations" element={<MyParticipationsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Live Extra Pending Event')).toBeInTheDocument();
    expect(screen.getByText('Extra slot granted, waiting for organizer review')).toBeInTheDocument();
    // The redesigned participation card replaces the long notice with a concise status note.
    expect(screen.queryByText(EXTRA_SLOT_PENDING_NOTICE)).not.toBeInTheDocument();
    expect(screen.getByText('Waitlist expired')).toBeInTheDocument();

    // Only the 2 confirmed ('registered') rows expose QR ticket links, including completed and canceled events.
    const ticketLinks = screen.getAllByRole('link', { name: /View ticket/i });
    expect(ticketLinks).toHaveLength(2);
    expect(ticketLinks.map((el) => el.getAttribute('href'))).toEqual(
      expect.arrayContaining([
        '/me/participations/reg-extra-completed/ticket',
        '/me/participations/reg-cancelled-ev/ticket',
      ]),
    );

    // Calendar actions are intentionally hidden on past participation cards.
    expect(screen.queryByRole('button', { name: /Add to calendar/i })).not.toBeInTheDocument();

    // Completed extra-slot attendee still gets the post-event feedback link
    const feedbackLink = screen.getByRole('link', { name: /Rate event/i });
    expect(feedbackLink).toHaveAttribute('href', '/events/ev-comp?tab=feedback');

    expect(rendered.container.querySelector('[style]')).toBeNull();
  });

  it('TC-UI-WL2-04: AdminEventsPage displays general vs extra capacity, active extra allocations, and hides stalled badges on completed/cancelled events with zero inline styles', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      jsonResponse({
        data: [
          {
            id: 'ev-live',
            title: 'Upcoming Rust Summit',
            status: 'published',
            starts_at: relativeIso(24),
            ends_at: relativeIso(28),
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'in_person', venue_name: 'Hall A' },
            capacity: 100,
            venue_capacity_limit: 120,
            registered_count: 103,
            general_registered_count: 100,
            extra_registered_count: 3,
            allocated_extra_count: 2,
            active_allocated_extra_count: 2,
            seats_remaining: 0,
            pending_application_count: 5,
            waitlisted_count: 8,
            stalled_pending_count: 2,
            registration_closes_at: null,
            cancellation_deadline: null,
            registration_window: { is_open: true, closes_at: null, waitlist_available: true },
            speaker_application_window: { enabled: true, is_open: true, closes_at: null },
            speaker_materials_closes_at: null,
            max_speakers: 6,
            approved_speaker_count: 3,
            published_at: relativeIso(-48),
            cancelled_at: null,
            cancellation_reason: null,
            created_at: relativeIso(-72),
            updated_at: relativeIso(-24),
          },
          {
            id: 'ev-done',
            title: 'Completed Rust Meetup',
            status: 'completed',
            starts_at: relativeIso(-48),
            ends_at: relativeIso(-44),
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'online', online_url: null },
            capacity: 50,
            venue_capacity_limit: null,
            registered_count: 52,
            general_registered_count: 50,
            extra_registered_count: 2,
            allocated_extra_count: 0,
            active_allocated_extra_count: 0,
            seats_remaining: 0,
            pending_application_count: 0,
            waitlisted_count: 0,
            stalled_pending_count: 4,
            registration_closes_at: null,
            cancellation_deadline: null,
            registration_window: { is_open: false, closes_at: null, waitlist_available: false },
            speaker_application_window: { enabled: false, is_open: false, closes_at: null },
            speaker_materials_closes_at: null,
            max_speakers: null,
            approved_speaker_count: 0,
            published_at: relativeIso(-96),
            cancelled_at: null,
            cancellation_reason: null,
            created_at: relativeIso(-120),
            updated_at: relativeIso(-44),
          },
        ],
        meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
      }),
    );

    const rendered = render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route path="/admin/events" element={<AdminEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Upcoming Rust Summit')).toBeInTheDocument();
    expect(screen.getByText('100 / 100')).toBeInTheDocument();
    expect(screen.getByText('+3 extra')).toBeInTheDocument();
    expect(screen.getByText('2 extra slots pending review')).toBeInTheDocument();
    expect(screen.getByText('Venue limit: 120')).toBeInTheDocument();
    expect(screen.getByText('2 expired applications')).toBeInTheDocument();
    // Completed event's stale stalled_pending_count (4) is suppressed
    expect(screen.queryByText('4 expired applications')).not.toBeInTheDocument();
    expect(rendered.container.querySelector('[style]')).toBeNull();
  });

  it('TC-UI-WL2-05: AdminEventFormPage locks capacity & venue limit on started published events (allowing non-capacity PATCH) and unlocks when starts_at is rescheduled to the future', async () => {
    const patchPayloads: Record<string, unknown>[] = [];
    const startedEvent = {
      id: 'ev-started',
      title: 'Ongoing Rust Workshop',
      description: 'Mô tả sự kiện đang diễn ra',
      status: 'published',
      starts_at: relativeIso(-1),
      ends_at: relativeIso(3),
      timezone: 'Asia/Ho_Chi_Minh',
      location: { type: 'online', online_url: 'https://meet.example.com/live' },
      capacity: 60,
      venue_capacity_limit: 80,
      registered_count: 55,
      general_registered_count: 50,
      extra_registered_count: 5,
      allocated_extra_count: 2,
      seats_remaining: 10,
      registration_closes_at: null,
      cancellation_deadline: null,
      registration_window: { is_open: false, closes_at: null },
      speaker_application_window: { enabled: false, is_open: false, closes_at: null },
      speaker_materials_closes_at: null,
      max_speakers: null,
      approved_speaker_count: 0,
      published_at: relativeIso(-48),
      cancelled_at: null,
      cancellation_reason: null,
      created_at: relativeIso(-72),
      updated_at: relativeIso(-2),
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-started' && (!init?.method || init.method === 'GET')) {
        return jsonResponse(startedEvent);
      }
      if (url === '/api/v1/admin/events/ev-started/capacity') {
        return jsonResponse({
          event_id: 'ev-started',
          event_status: 'published',
          is_expired: true,
          base_capacity: 60,
          venue_capacity_limit: 80,
          effective_venue_limit: 80,
          general_registered_count: 50,
          general_seats_remaining: 10,
          allocated_extra_count: 0,
          active_allocated_extra_count: 0,
          expired_extra_count: 2,
          consumed_extra_count: 5,
          released_extra_count: 0,
          effective_capacity: 65,
          total_registered_count: 55,
          eligible_general_pending_count: 0,
          open_general_review_slots: 10,
          over_staged_general_pending_count: 0,
          eligible_waitlist_count: 0,
          stalled_pending_count: 0,
          oldest_pending_age_seconds: null,
          pending_review_threshold_hours: 48,
          recent_audits: [],
        });
      }
      if (url === '/api/v1/admin/events/ev-started' && init?.method === 'PATCH') {
        const parsed = JSON.parse(String(init.body)) as Record<string, unknown>;
        patchPayloads.push(parsed);
        return jsonResponse({ ...startedEvent, ...parsed });
      }
      return jsonResponse({}, 404);
    });

    const rendered = render(
      <MemoryRouter initialEntries={['/admin/events/ev-started/edit']}>
        <Routes>
          <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
          <Route path="/admin/events/:eventId" element={<div>Detail Saved</div>} />
        </Routes>
      </MemoryRouter>,
    );

    const capInput = (await screen.findByLabelText(/Maximum capacity/i)) as HTMLInputElement;
    const venueInput = screen.getByLabelText(/Venue capacity limit/i) as HTMLInputElement;
    expect(capInput).toBeDisabled();
    expect(venueInput).toBeDisabled();
    expect(rendered.container.querySelector('[style]')).toBeNull();

    // Rescheduling starts_at & ends_at to future unlocks capacity + venue limit and shows capacity_change_reason when changed
    const startsInput = screen.getByLabelText(/Start time/i);
    const endsInput = screen.getByLabelText(/End time/i);
    fireEvent.change(startsInput, { target: { value: '2027-06-15T09:00' } });
    fireEvent.change(endsInput, { target: { value: '2027-06-15T12:00' } });

    expect(capInput).not.toBeDisabled();
    expect(venueInput).not.toBeDisabled();

    fireEvent.change(capInput, { target: { value: '70' } });
    fireEvent.change(venueInput, { target: { value: '90' } });
    const reasonField = await screen.findByLabelText(/Capacity change reason/i);
    fireEvent.change(reasonField, { target: { value: 'Dời lịch sang hội trường lớn hơn' } });

    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));

    await waitFor(() => {
      expect(patchPayloads).toHaveLength(1);
    });
    expect(patchPayloads[0]).toMatchObject({
      capacity: 70,
      venue_capacity_limit: 90,
      capacity_change_reason: 'Dời lịch sang hội trường lớn hơn',
    });
  });

  it('TC-UI-WL2-06: AdminEventDetailPage renders live API-85 capacity breakdown and submits API-84 Adjust Normal Capacity with mandatory reason', async () => {
    const capacityPatches: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-cap') {
        return jsonResponse({
          id: 'ev-cap',
          title: 'Capacity Management Conf',
          description: 'Chi tiết sự kiện',
          status: 'published',
          starts_at: relativeIso(48),
          ends_at: relativeIso(52),
          timezone: 'Asia/Ho_Chi_Minh',
          location: { type: 'in_person', venue_name: 'Main Hall' },
          capacity: 80,
          registered_count: 82,
          seats_remaining: 0,
          pending_application_count: 3,
          registration_closes_at: null,
          cancellation_deadline: null,
          registration_window: { is_open: true, closes_at: null },
          speaker_application_window: { enabled: false, is_open: false, closes_at: null },
          speaker_materials_closes_at: null,
          max_speakers: null,
          approved_speaker_count: 0,
          published_at: relativeIso(-24),
          cancelled_at: null,
          cancellation_reason: null,
          created_at: relativeIso(-48),
          updated_at: relativeIso(-12),
        });
      }
      if (url === '/api/v1/admin/events/ev-cap/capacity' && (!init?.method || init.method === 'GET')) {
        return jsonResponse({
          event_id: 'ev-cap',
          event_status: 'published',
          is_expired: false,
          base_capacity: 80,
          venue_capacity_limit: 110,
          effective_venue_limit: 110,
          general_registered_count: 79,
          general_seats_remaining: 1,
          allocated_extra_count: 2,
          active_allocated_extra_count: 2,
          expired_extra_count: 0,
          consumed_extra_count: 3,
          released_extra_count: 1,
          effective_capacity: 85,
          total_registered_count: 82,
          eligible_general_pending_count: 1,
          open_general_review_slots: 0,
          over_staged_general_pending_count: 0,
          eligible_waitlist_count: 4,
          stalled_pending_count: 1,
          oldest_pending_age_seconds: 54 * 3600,
          pending_review_threshold_hours: 48,
          recent_audits: [
            {
              id: 'aud-1',
              actor: { id: 'u-admin', name: 'Admin One' },
              previous_capacity: 70,
              new_capacity: 80,
              previous_venue_limit: 100,
              new_venue_limit: 110,
              reason: 'Bổ sung 10 ghế dãy giữa',
              auto_promoted_count: 2,
              source_endpoint: 'adjust_capacity',
              created_at: relativeIso(-6),
            },
          ],
        });
      }
      if (url === '/api/v1/admin/events/ev-cap/capacity' && init?.method === 'PATCH') {
        const body = JSON.parse(String(init.body));
        capacityPatches.push(body);
        return jsonResponse({
          event_id: 'ev-cap',
          event_status: 'published',
          is_expired: false,
          base_capacity: 95,
          venue_capacity_limit: 120,
          effective_venue_limit: 120,
          general_registered_count: 79,
          general_seats_remaining: 16,
          allocated_extra_count: 2,
          active_allocated_extra_count: 2,
          expired_extra_count: 0,
          consumed_extra_count: 3,
          released_extra_count: 1,
          effective_capacity: 100,
          total_registered_count: 82,
          eligible_general_pending_count: 4,
          open_general_review_slots: 12,
          over_staged_general_pending_count: 0,
          eligible_waitlist_count: 1,
          stalled_pending_count: 1,
          oldest_pending_age_seconds: 54 * 3600,
          pending_review_threshold_hours: 48,
          auto_promoted_count: 3,
          recent_audits: [],
        });
      }
      if (url.startsWith('/api/v1/admin/events/ev-cap/extra-slots')) return jsonResponse(EMPTY_PAGE);
      if (url.startsWith('/api/v1/admin/events/ev-cap/registrations')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          summary: { waitlisted: 4, pending: 3, registered: 82, rejected: 0, cancelled: 0 },
        });
      }
      if (url.startsWith('/api/v1/admin/events/ev-cap/speaker-submissions')) return jsonResponse(EMPTY_PAGE);
      if (url.startsWith('/api/v1/admin/events/ev-cap/notification-summary')) {
        return jsonResponse({ by_type: [], totals: { queued: 0, sending: 0, sent: 0, failed: 0, skipped: 0 } });
      }
      return jsonResponse({}, 404);
    });

    const rendered = render(
      <MemoryRouter initialEntries={['/admin/events/ev-cap']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('79 / 80 general seats')).toBeInTheDocument();
    expect(screen.getByText('1 expired applications')).toBeInTheDocument();
    expect(screen.getByText(/Bổ sung 10 ghế dãy giữa/i)).toBeInTheDocument();
    expect(rendered.container.querySelector('[style]')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Adjust capacity/i }));
    const dialog = await screen.findByRole('dialog');

    // Empty reason is blocked client-side
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save capacity adjustment' }));
    expect(
      await within(dialog).findByText(/Enter a reason for the capacity change/i),
    ).toBeInTheDocument();
    expect(capacityPatches).toHaveLength(0);

    fireEvent.change(within(dialog).getByLabelText(/New general capacity/i), {
      target: { value: '95' },
    });
    fireEvent.change(within(dialog).getByLabelText(/Venue capacity limit/i), {
      target: { value: '120' },
    });
    fireEvent.change(within(dialog).getByLabelText(/Reason for capacity adjustment/i), {
      target: { value: 'Mở rộng thêm khu vực cánh phải hội trường' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save capacity adjustment' }));

    await waitFor(() => {
      expect(capacityPatches).toEqual([
        {
          capacity: 95,
          venue_capacity_limit: 120,
          reason: 'Mở rộng thêm khu vực cánh phải hội trường',
        },
      ]);
    });
    expect(
      await screen.findByText(/Updated general capacity to 95\. Automatically moved 3 applicants from the waitlist to pending review/i),
    ).toBeInTheDocument();
  });

  it('TC-UI-WL2-07: AdminEventDetailPage supports API-87/API-88 extra-slot revocation and renders past/completed breakdown without expired_extra_count inflating effective_capacity', async () => {
    const revokeCalls: { url: string; body: unknown }[] = [];
    let isCompleted = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-x') {
        return jsonResponse({
          id: 'ev-x',
          title: isCompleted ? 'Completed Summit' : 'Live Summit',
          description: 'Mô tả',
          status: isCompleted ? 'completed' : 'published',
          starts_at: isCompleted ? relativeIso(-10) : relativeIso(24),
          ends_at: isCompleted ? relativeIso(-6) : relativeIso(28),
          timezone: 'Asia/Ho_Chi_Minh',
          location: { type: 'online', online_url: null },
          capacity: 50,
          registered_count: 52,
          seats_remaining: 0,
          registration_closes_at: null,
          cancellation_deadline: null,
          registration_window: { is_open: !isCompleted, closes_at: null },
          speaker_application_window: { enabled: false, is_open: false, closes_at: null },
          speaker_materials_closes_at: null,
          max_speakers: null,
          approved_speaker_count: 0,
          published_at: relativeIso(-48),
          cancelled_at: null,
          cancellation_reason: null,
          created_at: relativeIso(-72),
          updated_at: relativeIso(-6),
        });
      }
      if (url === '/api/v1/admin/events/ev-x/capacity') {
        return jsonResponse({
          event_id: 'ev-x',
          event_status: isCompleted ? 'completed' : 'published',
          is_expired: isCompleted,
          base_capacity: 50,
          venue_capacity_limit: 60,
          effective_venue_limit: 60,
          general_registered_count: 50,
          general_seats_remaining: 0,
          allocated_extra_count: isCompleted ? 0 : 1,
          active_allocated_extra_count: isCompleted ? 0 : 1,
          expired_extra_count: isCompleted ? 3 : 0,
          consumed_extra_count: 2,
          released_extra_count: 1,
          // On completed event: effective_capacity = 50 + 2 = 52 (3 expired NOT added!)
          effective_capacity: isCompleted ? 52 : 53,
          total_registered_count: 52,
          eligible_general_pending_count: 0,
          open_general_review_slots: 0,
          over_staged_general_pending_count: 0,
          eligible_waitlist_count: 0,
          stalled_pending_count: 0,
          oldest_pending_age_seconds: null,
          pending_review_threshold_hours: 48,
          recent_audits: [],
        });
      }
      if (url === '/api/v1/admin/extra-slots/alloc-1/revoke' && init?.method === 'POST') {
        revokeCalls.push({ url, body: JSON.parse(String(init.body)) });
        return jsonResponse({ id: 'alloc-1', status: 'revoked', effective_status: 'revoked' });
      }
      if (url.startsWith('/api/v1/admin/events/ev-x/extra-slots')) {
        return jsonResponse({
          data: [
            {
              id: 'alloc-1',
              event_id: 'ev-x',
              registration_id: 'reg-ben-1',
              beneficiary: { id: 'u-ben-1', name: 'Pham Minh D', email: 'd@example.com' },
              participation_status: 'pending',
              status: isCompleted ? 'expired' : 'allocated',
              effective_status: isCompleted ? 'expired' : 'allocated',
              granted_by: { id: 'u-admin', name: 'Admin One' },
              grant_reason: 'Khách mời trường đại học đối tác',
              fifo_override: true,
              fifo_override_reason: 'Đại diện khoa CNTT',
              original_fifo_position: 4,
              revoked_by: null,
              revoked_reason: null,
              created_at: relativeIso(-12),
              consumed_at: null,
              released_at: null,
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
        });
      }
      if (url.startsWith('/api/v1/admin/events/ev-x/registrations')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          summary: { waitlisted: 0, pending: 0, registered: 52, rejected: 0, cancelled: 0 },
        });
      }
      if (url.startsWith('/api/v1/admin/events/ev-x/speaker-submissions')) return jsonResponse(EMPTY_PAGE);
      if (url.startsWith('/api/v1/admin/events/ev-x/notification-summary')) {
        return jsonResponse({ by_type: [], totals: { queued: 0, sending: 0, sent: 0, failed: 0, skipped: 0 } });
      }
      return jsonResponse({}, 404);
    });

    const liveView = render(
      <MemoryRouter initialEntries={['/admin/events/ev-x']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Pham Minh D')).toBeInTheDocument();
    expect(screen.getByText(/Original waitlist position: #4/i)).toBeInTheDocument();
    expect(screen.getByText(/Đại diện khoa CNTT/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Revoke slot' }));

    const revokeDialog = await screen.findByRole('dialog');
    fireEvent.change(within(revokeDialog).getByLabelText(/Reason for revoking extra slot/i), {
      target: { value: 'Đổi đại diện tham dự từ phía đối tác' },
    });
    fireEvent.click(within(revokeDialog).getByRole('button', { name: 'Confirm revoke slot' }));

    await waitFor(() => {
      expect(revokeCalls).toEqual([
        {
          url: '/api/v1/admin/extra-slots/alloc-1/revoke',
          body: { reason: 'Đổi đại diện tham dự từ phía đối tác' },
        },
      ]);
    });
    liveView.unmount();

    // Past / completed event: Adjust button disabled with explanation & expired_extra_count shown separately
    isCompleted = true;
    render(
      <MemoryRouter initialEntries={['/admin/events/ev-x']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Completed Summit')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Adjust capacity/i })).toBeDisabled();
    expect(
      screen.getByText('Event has ended. Capacity cannot be adjusted.'),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(/do not count toward total effective capacity/i),
    ).toBeInTheDocument();
    expect((await screen.findAllByText(/Expired unused/i)).length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByRole('button', { name: 'Revoke slot' })).not.toBeInTheDocument();
  });

  it('TC-UI-WL2-08: AdminWaitlistPage filters by lifecycle and opens confirmation modal on 409 over_capacity_confirmation_required before re-submitting confirm_over_capacity=true', async () => {
    const queriedUrls: string[] = [];
    const promoteNextBodies: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/waitlist')) {
        queriedUrls.push(url);
        return jsonResponse({
          data: [
            {
              id: 'wl-1',
              event_id: 'ev-1',
              event_title: 'Rust Async Deep Dive',
              event_status: 'published',
              event_starts_at: relativeIso(36),
              event_capacity: 20,
              event_registered_count: 19,
              seats_remaining: 1,
              active_pending_count: 0,
              open_general_review_slots: 1,
              allocated_extra_count: 2,
              stalled_pending_count: 1,
              user: { id: 'u-1', name: 'Applicant One', email: 'u1@example.com', status: 'active' },
              status: 'waitlisted',
              effective_status: 'waitlisted',
              fifo_position: 1,
              waitlisted_at: relativeIso(-5),
              source_type: 'direct',
              source_speaker_submission_id: null,
              reason: 'Quan tâm sâu về Tokio runtime.',
              is_eligible_for_auto_promote: true,
              can_promote_fifo: true,
              can_promote_with_override: false,
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
        });
      }
      if (url === '/api/v1/admin/events/ev-1/waitlist/promote-next' && init?.method === 'POST') {
        const parsed = JSON.parse(String(init.body)) as {
          count: number;
          confirm_over_capacity?: boolean;
        };
        promoteNextBodies.push(parsed);
        if (!parsed.confirm_over_capacity) {
          return jsonResponse(
            {
              error: 'over_capacity_confirmation_required',
              error_description: 'Requires confirmation',
              errors: {
                candidate_promote_count: [{ code: '3' }],
                open_general_review_slots: [{ code: '1' }],
                over_capacity_count: [{ code: '2' }],
                base_capacity: [{ code: '20' }],
                general_registered_count: [{ code: '19' }],
                eligible_general_pending_count: [{ code: '0' }],
              },
            },
            409,
          );
        }
        return jsonResponse({
          promoted_count: 3,
          promoted: [],
          remaining_eligible_waitlist: 0,
        });
      }
      return jsonResponse({}, 404);
    });

    const rendered = render(
      <MemoryRouter initialEntries={['/admin/waitlist?event_id=ev-1']}>
        <Routes>
          <Route path="/admin/waitlist" element={<AdminWaitlistPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Applicant One/)).toBeInTheDocument();
    expect(rendered.container.querySelector('[style]')).toBeNull();

    // Lifecycle filter sends lifecycle=expired
    fireEvent.change(screen.getByLabelText('Event lifecycle'), {
      target: { value: 'expired' },
    });
    await waitFor(() => {
      expect(queriedUrls.some((u) => u.includes('lifecycle=expired'))).toBe(true);
    });

    // Submit batch promote-next count=3 -> triggers 409 confirmation dialog
    fireEvent.change(screen.getByLabelText(/Move first N applicants to pending review/i), {
      target: { value: '3' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Move in FIFO order' }));

    const confirmModal = await screen.findByRole('dialog');
    expect(within(confirmModal).getAllByText(/only/i).length).toBeGreaterThan(0);
    expect(promoteNextBodies).toEqual([{ count: 3 }]);

    fireEvent.click(
      within(confirmModal).getByRole('button', { name: 'Confirm promotion beyond open slots' }),
    );

    await waitFor(() => {
      expect(promoteNextBodies).toEqual([
        { count: 3 },
        { count: 3, confirm_over_capacity: true },
      ]);
    });
    expect(await screen.findByText(/Moved 3 people to pending review/i)).toBeInTheDocument();
  });

  it('TC-UI-WL2-09: AdminWaitlistPage multi-select API-86 targeted extra slots allows contiguous FIFO prefix (#1, #2) without override and requires fifo_override_reason when skipping #2 (#1, #3)', async () => {
    const extraSlotPosts: unknown[] = [];

    const makeWaitlistItem = (pos: number, eventId = 'ev-1', eventTitle = 'Rust Conf') => ({
      id: `wl-${eventId}-${pos}`,
      event_id: eventId,
      event_title: eventTitle,
      event_status: 'published',
      event_starts_at: relativeIso(48),
      event_capacity: 30,
      event_registered_count: 30,
      seats_remaining: 0,
      active_pending_count: 0,
      open_general_review_slots: 0,
      user: {
        id: `u-${eventId}-${pos}`,
        name: `User ${eventId} #${pos}`,
        email: `u${pos}@example.com`,
        status: 'active',
      },
      status: 'waitlisted',
      effective_status: 'waitlisted',
      fifo_position: pos,
      waitlisted_at: relativeIso(-10 + pos),
      source_type: 'direct',
      source_speaker_submission_id: null,
      reason: 'Lý do tham dự hợp lệ.',
      is_eligible_for_auto_promote: true,
      can_promote_fifo: pos === 1,
      can_promote_with_override: pos > 1,
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/waitlist')) {
        return jsonResponse({
          data: [
            makeWaitlistItem(1, 'ev-1'),
            makeWaitlistItem(2, 'ev-1'),
            makeWaitlistItem(3, 'ev-1'),
            makeWaitlistItem(1, 'ev-2', 'Other Event'),
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 4 },
        });
      }
      if (url === '/api/v1/admin/events/ev-1/extra-slots' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        extraSlotPosts.push(body);
        return jsonResponse(
          {
            granted_count: body.registration_ids.length,
            promoted_from_waitlist_count: body.registration_ids.length,
            converted_from_pending_count: 0,
            auto_promoted_from_waitlist_count: 0,
            allocated_extra_count: body.registration_ids.length,
            allocations: [],
          },
          201,
        );
      }
      return jsonResponse({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/waitlist']}>
        <Routes>
          <Route path="/admin/waitlist" element={<AdminWaitlistPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const cb1 = await screen.findByLabelText('Select extra slot for User ev-1 #1');

    // Selecting #1 and #3 (skipping #2) disables cross-event checkbox and requires FIFO override reason
    fireEvent.click(cb1);
    fireEvent.click(screen.getByLabelText('Select extra slot for User ev-1 #3'));
    expect(screen.getByLabelText('Select extra slot for User ev-2 #1')).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: 'Allocate extra slot (2)' }));
    const modal = await screen.findByRole('dialog');
    expect(within(modal).getByText(EXTRA_SLOT_PENDING_NOTICE)).toBeInTheDocument();
    expect(within(modal).getByLabelText(/Reason for skipping FIFO order/i)).toBeInTheDocument();

    fireEvent.change(within(modal).getByLabelText(/Reason for allocating extra slot/i), {
      target: { value: 'Cấp suất đại diện đối tác đồng tổ chức' },
    });
    // Missing FIFO override reason is blocked
    fireEvent.click(within(modal).getByRole('button', { name: 'Confirm extra slot' }));
    expect(
      await within(modal).findByText(/Enter a reason for skipping the waitlist FIFO order/i),
    ).toBeInTheDocument();
    expect(extraSlotPosts).toHaveLength(0);

    fireEvent.change(within(modal).getByLabelText(/Reason for skipping FIFO order/i), {
      target: { value: 'Hai đại diện thuộc đoàn khách mời chính thức' },
    });
    fireEvent.click(within(modal).getByRole('button', { name: 'Confirm extra slot' }));

    await waitFor(() => {
      expect(extraSlotPosts).toEqual([
        {
          registration_ids: ['wl-ev-1-1', 'wl-ev-1-3'],
          grant_reason: 'Cấp suất đại diện đối tác đồng tổ chức',
          override_fifo: true,
          fifo_override_reason: 'Hai đại diện thuộc đoàn khách mời chính thức',
        },
      ]);
    });

    // Contiguous prefix (#1 and #2) does NOT require FIFO override
    fireEvent.click(await screen.findByLabelText('Select extra slot for User ev-1 #1'));
    fireEvent.click(screen.getByLabelText('Select extra slot for User ev-1 #2'));
    fireEvent.click(screen.getByRole('button', { name: 'Allocate extra slot (2)' }));

    const contiguousModal = await screen.findByRole('dialog');
    expect(
      within(contiguousModal).queryByLabelText(/Reason for skipping FIFO order/i),
    ).not.toBeInTheDocument();
    fireEvent.change(within(contiguousModal).getByLabelText(/Reason for allocating extra slot/i), {
      target: { value: 'Bổ sung 2 ghế khu vực khách mời đầu hàng chờ' },
    });
    fireEvent.click(
      within(contiguousModal).getByRole('button', { name: 'Confirm extra slot' }),
    );

    await waitFor(() => {
      expect(extraSlotPosts).toHaveLength(2);
    });
    expect(extraSlotPosts[1]).toEqual({
      registration_ids: ['wl-ev-1-1', 'wl-ev-1-2'],
      grant_reason: 'Bổ sung 2 ghế khu vực khách mời đầu hàng chờ',
    });
  });

  it('TC-UI-WL2-10: AdminWaitlistPage disables promote/extra-slot controls on started & completed events with English explanations while keeping post-start Reject (API-69) active on started published events', async () => {
    const rejectCalls: { url: string; body: unknown }[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/admin/waitlist/wl-started/reject' && init?.method === 'POST') {
        rejectCalls.push({ url, body: JSON.parse(String(init.body)) });
        return jsonResponse({ id: 'wl-started', status: 'rejected' });
      }
      if (url.startsWith('/api/v1/admin/waitlist')) {
        return jsonResponse({
          data: [
            {
              id: 'wl-started',
              event_id: 'ev-started',
              event_title: 'Started Published Event',
              event_status: 'published',
              event_starts_at: relativeIso(-1),
              event_capacity: 30,
              event_registered_count: 30,
              seats_remaining: 0,
              active_pending_count: 0,
              stalled_pending_count: 3,
              user: { id: 'u-s1', name: 'Started Waiter', email: 's1@example.com', status: 'active' },
              status: 'waitlisted',
              effective_status: 'waitlist_expired',
              fifo_position: null,
              waitlisted_at: relativeIso(-24),
              source_type: 'speaker_fallback',
              source_speaker_submission_id: 'sub-1',
              reason: 'Lý do dự phòng.',
              is_eligible_for_auto_promote: false,
              can_promote_fifo: false,
              can_promote_with_override: false,
            },
            {
              id: 'wl-completed',
              event_id: 'ev-comp',
              event_title: 'Completed Event',
              event_status: 'completed',
              event_starts_at: relativeIso(-48),
              event_capacity: 30,
              event_registered_count: 30,
              seats_remaining: 0,
              active_pending_count: 0,
              stalled_pending_count: 2,
              user: { id: 'u-c1', name: 'Completed Waiter', email: 'c1@example.com', status: 'active' },
              status: 'waitlisted',
              effective_status: 'event_completed',
              fifo_position: null,
              waitlisted_at: relativeIso(-72),
              source_type: 'direct',
              source_speaker_submission_id: null,
              reason: 'Lý do đăng ký.',
              is_eligible_for_auto_promote: false,
              can_promote_fifo: false,
              can_promote_with_override: false,
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
        });
      }
      return jsonResponse({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/waitlist']}>
        <Routes>
          <Route path="/admin/waitlist" element={<AdminWaitlistPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Waitlist expired')).toBeInTheDocument();
    expect(screen.getByText('Event completed')).toBeInTheDocument();
    expect(screen.queryByText(/overdue application/i)).not.toBeInTheDocument();

    const promoteBtns = screen.getAllByRole('button', { name: 'Move to review' });
    promoteBtns.forEach((btn) => expect(btn).toBeDisabled());
    const grantBtns = screen.getAllByRole('button', { name: 'Allocate extra slot' });
    grantBtns.forEach((btn) => expect(btn).toBeDisabled());

    const rejectBtns = screen.getAllByRole('button', { name: 'Reject' });
    // Started published event keeps Reject enabled; completed event disables it
    expect(rejectBtns[0]).not.toBeDisabled();
    expect(rejectBtns[1]).toBeDisabled();

    fireEvent.click(rejectBtns[0]);
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/Rejection reason/i), {
      target: { value: 'Đóng hồ sơ danh sách chờ sau khi sự kiện đã bắt đầu.' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm rejection' }));

    await waitFor(() => {
      expect(rejectCalls).toEqual([
        {
          url: '/api/v1/admin/waitlist/wl-started/reject',
          body: { review_note: 'Đóng hồ sơ danh sách chờ sau khi sự kiện đã bắt đầu.' },
        },
      ]);
    });
  });

  it('TC-UI-WL2-11: AdminRegistrationsQueuePage defaults pending sort to priority, filters by queue_category & stalled=true, submits Priority Override API-50, and grants API-86 extra slots to pending rows', async () => {
    const getUrls: string[] = [];
    const approveCalls: unknown[] = [];
    const grantCalls: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/registrations') && (!init?.method || init.method === 'GET')) {
        getUrls.push(url);
        return jsonResponse({
          data: [
            {
              id: 'reg-rank-2',
              status: 'pending',
              effective_status: 'pending',
              capacity_source: null,
              queue_category: 'promoted_waitlist',
              priority_rank: 2,
              pending_since: relativeIso(-52),
              pending_age_seconds: 52 * 3600,
              is_stalled: true,
              extra_slot: null,
              applied_at: relativeIso(-70),
              registered_at: null,
              cancelled_at: null,
              applicant: {
                id: 'u-p2',
                name: 'Promoted Applicant Two',
                email: 'p2@example.com',
                status: 'active',
              },
              event: {
                id: 'ev-q',
                title: 'Queue Fairness Event',
                status: 'published',
                starts_at: relativeIso(24),
                ends_at: relativeIso(28),
                capacity: 50,
                registered_count: 45,
                seats_remaining: 5,
                extra_registered_count: 1,
              },
              application: {
                reason: 'Tôi muốn tham dự phiên thảo luận thiết kế API.',
                source_type: 'direct',
                source_speaker_submission_id: null,
                waitlisted_at: relativeIso(-70),
                promoted_at: relativeIso(-52),
                promotion_mode: 'auto_fifo',
                original_waitlist_position: 1,
                promoted_by: null,
                promotion_override_reason: null,
                reviewed_by: null,
                reviewed_at: null,
                review_note: null,
              },
              review: {
                can_approve: false,
                can_approve_with_priority_override: true,
                can_reject: true,
                approve_blocked_reason: 'priority_ahead',
              },
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
        });
      }
      if (url === '/api/v1/admin/registrations/reg-rank-2/approve' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        approveCalls.push(body);
        return jsonResponse({ id: 'reg-rank-2', status: 'registered' });
      }
      if (url === '/api/v1/admin/events/ev-q/extra-slots' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        grantCalls.push(body);
        return jsonResponse(
          {
            granted_count: 1,
            promoted_from_waitlist_count: 0,
            converted_from_pending_count: 1,
            auto_promoted_from_waitlist_count: 1,
            allocated_extra_count: 1,
            allocations: [],
          },
          201,
        );
      }
      return jsonResponse({}, 404);
    });

    const rendered = render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <Routes>
          <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Promoted Applicant Two')).toBeInTheDocument();
    expect(getUrls[0]).toContain('sort=priority');
    expect(screen.getByText('Rank #2')).toBeInTheDocument();
    expect(screen.getByText('Promoted from waitlist (#1)')).toBeInTheDocument();
    expect(screen.getByText('Automatic FIFO')).toBeInTheDocument();
    expect(screen.getByText('Review overdue')).toBeInTheDocument();
    expect(rendered.container.querySelector('[style]')).toBeNull();

    // Toggle stalled=true and queue_category=targeted_extra
    const stalledToggle = screen.getByRole('button', { name: /Expired applications only/i });
    expect(stalledToggle).toHaveAttribute('aria-pressed', 'false');
    fireEvent.click(stalledToggle);
    await waitFor(() => {
      expect(getUrls.some((u) => u.includes('stalled=true'))).toBe(true);
    });

    fireEvent.change(screen.getByLabelText('Filter by queue source'), {
      target: { value: 'targeted_extra' },
    });
    await waitFor(() => {
      expect(getUrls.some((u) => u.includes('queue_category=targeted_extra'))).toBe(true);
    });

    // Priority Override modal
    fireEvent.click(screen.getByRole('button', { name: 'Approve out of order' }));
    const overrideModal = await screen.findByRole('dialog');
    fireEvent.change(within(overrideModal).getByLabelText(/Reason for priority override/i), {
      target: { value: 'Cần xác nhận lịch công tác sớm cho đại biểu tỉnh xa' },
    });
    fireEvent.change(within(overrideModal).getByLabelText(/Approval note for the applicant/i), {
      target: { value: 'Chào mừng bạn đến với sự kiện!' },
    });
    fireEvent.click(
      within(overrideModal).getByRole('button', { name: 'Confirm out-of-order approval' }),
    );

    await waitFor(() => {
      expect(approveCalls).toEqual([
        {
          override_priority: true,
          override_reason: 'Cần xác nhận lịch công tác sớm cho đại biểu tỉnh xa',
          review_note: 'Chào mừng bạn đến với sự kiện!',
        },
      ]);
    });

    // Grant targeted extra slot directly from pending row
    fireEvent.click(await screen.findByRole('button', { name: /Allocate extra slot/i }));
    const grantModal = await screen.findByRole('dialog');
    fireEvent.change(within(grantModal).getByLabelText(/Reason for allocating extra slot/i), {
      target: { value: 'Chuyển sang suất khách mời riêng để nhường ghế thường' },
    });
    fireEvent.click(within(grantModal).getByRole('button', { name: 'Confirm extra slot' }));

    await waitFor(() => {
      expect(grantCalls).toEqual([
        {
          registration_ids: ['reg-rank-2'],
          grant_reason: 'Chuyển sang suất khách mời riêng để nhường ghế thường',
        },
      ]);
    });
  });

  it('TC-UI-WL2-12: AdminRegistrationDetailPage handles 409 approval_priority_violation race, revokes unused extra slots (API-88), and enforces past-event locks while keeping post-start Reject (API-51) active', async () => {
    const approvePayloads: unknown[] = [];
    const revokeCalls: { url: string; body: unknown }[] = [];
    const rejectPayloads: unknown[] = [];
    let isStartedPastEvent = false;

    const buildDetail = () => ({
      id: 'reg-det-1',
      status: 'pending',
      effective_status: isStartedPastEvent ? 'application_expired' : 'pending',
      capacity_source: null,
      queue_category: 'targeted_extra',
      priority_rank: isStartedPastEvent ? null : 1,
      pending_since: relativeIso(-60),
      pending_age_seconds: isStartedPastEvent ? null : 60 * 3600,
      is_stalled: true,
      extra_slot: {
        allocation_id: 'alloc-det-1',
        status: 'allocated',
        effective_status: isStartedPastEvent ? 'expired' : 'allocated',
        grant_reason: 'Khách mời danh dự ban chuyên môn',
        granted_at: relativeIso(-12),
      },
      applied_at: relativeIso(-60),
      registered_at: null,
      cancelled_at: null,
      applicant: {
        id: 'u-det',
        name: 'Hoang Thi E',
        email: 'e@example.com',
        status: 'active',
      },
      event: {
        id: 'ev-det',
        title: 'Detail Review Workshop',
        status: 'published',
        starts_at: isStartedPastEvent ? relativeIso(-2) : relativeIso(24),
        ends_at: relativeIso(4),
        capacity: 40,
        registered_count: 40,
        seats_remaining: 0,
        extra_registered_count: 0,
        active_allocated_extra_count: isStartedPastEvent ? 0 : 1,
        open_general_review_slots: 0,
        eligible_general_pending_count: 2,
      },
      application: {
        reason: 'Tham gia trao đổi chuyên đề bảo mật ứng dụng.',
        source_type: 'direct',
        source_speaker_submission_id: null,
        waitlisted_at: null,
        promoted_at: null,
        reviewed_by: null,
        reviewed_at: null,
        review_note: null,
      },
      review: {
        can_approve: !isStartedPastEvent,
        can_approve_with_priority_override: false,
        can_reject: true,
        approve_blocked_reason: isStartedPastEvent ? 'event_started' : null,
      },
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/admin/registrations/reg-det-1' && (!init?.method || init.method === 'GET')) {
        return jsonResponse(buildDetail());
      }
      if (url === '/api/v1/admin/registrations/reg-det-1/approve' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { override_priority?: boolean };
        approvePayloads.push(body);
        if (!body.override_priority) {
          return jsonResponse(
            {
              error: 'approval_priority_violation',
              error_description: 'Priority ahead',
              errors: {
                priority_rank: [{ code: '2' }],
                ahead_count: [{ code: '1' }],
              },
            },
            409,
          );
        }
        return jsonResponse({
          ...buildDetail(),
          status: 'registered',
          effective_status: 'registered',
          capacity_source: 'targeted_extra',
          registered_at: relativeIso(0),
        });
      }
      if (url === '/api/v1/admin/extra-slots/alloc-det-1/revoke' && init?.method === 'POST') {
        revokeCalls.push({ url, body: JSON.parse(String(init.body)) });
        return jsonResponse({ id: 'alloc-det-1', status: 'revoked', effective_status: 'revoked' });
      }
      if (url === '/api/v1/admin/registrations/reg-det-1/reject' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        rejectPayloads.push(body);
        return jsonResponse({ ...buildDetail(), status: 'rejected', effective_status: 'rejected' });
      }
      return jsonResponse({}, 404);
    });

    const liveRender = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-det-1']}>
        <Routes>
          <Route
            path="/admin/registrations/:registrationId"
            element={<AdminRegistrationDetailPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Hoang Thi E')).toBeInTheDocument();
    expect(screen.getAllByText('Targeted extra slot').length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText('Review overdue')).toBeInTheDocument();
    expect(liveRender.container.querySelector('[style]')).toBeNull();

    // Revoke unused allocated extra slot via API-88
    fireEvent.click(screen.getByRole('button', { name: /Revoke extra slot/i }));
    const revokeModal = await screen.findByRole('dialog');
    fireEvent.change(within(revokeModal).getByLabelText(/Reason for revoking extra slot/i), {
      target: { value: 'Chuyển về hàng chờ xét duyệt chung' },
    });
    fireEvent.click(within(revokeModal).getByRole('button', { name: 'Confirm revoke slot' }));

    await waitFor(() => {
      expect(revokeCalls).toEqual([
        {
          url: '/api/v1/admin/extra-slots/alloc-det-1/revoke',
          body: { reason: 'Chuyển về hàng chờ xét duyệt chung' },
        },
      ]);
    });

    // Clicking Approve application hits live 409 approval_priority_violation -> opens Priority Override modal
    fireEvent.click(await screen.findByRole('button', { name: 'Approve application' }));
    const priorityModal = await screen.findByRole('dialog');
    expect(within(priorityModal).getByText(/ranked #2/i)).toBeInTheDocument();

    fireEvent.change(within(priorityModal).getByLabelText(/Reason for priority override/i), {
      target: { value: 'Đã xác minh lịch trình ưu tiên của diễn giả khách mời' },
    });
    fireEvent.click(
      within(priorityModal).getByRole('button', { name: 'Confirm out-of-order approval' }),
    );

    await waitFor(() => {
      expect(approvePayloads).toHaveLength(2);
    });
    expect(approvePayloads[1]).toEqual({
      override_priority: true,
      override_reason: 'Đã xác minh lịch trình ưu tiên của diễn giả khách mời',
    });
    liveRender.unmount();

    // Started past published event: stalled warning hidden, Approve & Revoke disabled, post-start Reject (API-51) active!
    isStartedPastEvent = true;
    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-det-1']}>
        <Routes>
          <Route
            path="/admin/registrations/:registrationId"
            element={<AdminRegistrationDetailPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Application expired')).toBeInTheDocument();
    expect(screen.queryByText('Review overdue')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Approve application' })).toBeDisabled();

    const rejectBox = screen.getByLabelText(/Rejection reason/i);
    fireEvent.change(rejectBox, {
      target: { value: 'Đóng hồ sơ tồn đọng sau khi sự kiện đã bắt đầu.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Reject application' }));

    await waitFor(() => {
      expect(rejectPayloads).toEqual([
        { review_note: 'Đóng hồ sơ tồn đọng sau khi sự kiện đã bắt đầu.' },
      ]);
    });
  });
});
