import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import * as AuthCtx from '@/context/AuthContext';
import * as RealtimeCtx from '@/context/RealtimeContext';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import type { StreamSubscriptionSpec } from '@/lib/eventStream';
import { DISABLED_REALTIME_CONFIG, REALTIME_MODULE_KEYS } from '@/lib/realtimeApi';
import * as adminAuth from '@/components/admin/useSafeAuthUser';
import { RecommendedEventsSection } from '@/components/events/RecommendedEventsSection';
import { AdminEventDetailPage } from '@/pages/admin/AdminEventDetailPage';
import { AdminEventsPage } from '@/pages/admin/AdminEventsPage';
import { AdminRegistrationDetailPage } from '@/pages/admin/AdminRegistrationDetailPage';
import { AdminRegistrationsQueuePage } from '@/pages/admin/AdminRegistrationsQueuePage';
import { EventDetailPage } from '@/pages/public/EventDetailPage';
import { EventsDiscoveryPage } from '@/pages/public/EventsDiscoveryPage';
import type {
  AdminEventSummaryView,
  AdminEventView,
  AdminRegistrationView,
  AttendeeView,
  EventView,
  NotificationSummaryView,
  RecommendedEventItemView,
  UserView,
} from '@/types/api';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function captureRealtime() {
  const activeSubs = new Set<StreamSubscriptionSpec>();
  const allModules = Object.fromEntries(REALTIME_MODULE_KEYS.map((k) => [k, true]));
  vi.spyOn(RealtimeCtx, 'useRealtime').mockReturnValue({
    config: { ...DISABLED_REALTIME_CONFIG, enabled: true, modules: allModules },
    status: 'live',
    configLoaded: true,
    isModuleEnabled: () => true,
    subscribe: (spec) => {
      activeSubs.add(spec);
      return () => {
        activeSubs.delete(spec);
      };
    },
    applyServerConfig: vi.fn(),
    refreshConfig: vi.fn(async () => DISABLED_REALTIME_CONFIG),
  });

  let nextId = 1;
  const emitInvalidation = (
    topic: string,
    module?: StreamSubscriptionSpec['module'],
  ) => {
    const targets = Array.from(activeSubs).filter((sub) => {
      if (module && sub.module !== module) return false;
      return (
        sub.topics.includes(topic) ||
        Boolean(sub.prefixTopics?.some((prefix) => topic.startsWith(prefix)))
      );
    });
    act(() => {
      for (const sub of targets) {
        sub.onInvalidate({
          event_id: `evt-${nextId++}`,
          topic,
          module: sub.module,
          version: nextId,
          timestamp: '2026-12-16T04:00:00Z',
        });
      }
    });
  };

  return { activeSubs, emitInvalidation };
}

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan@example.test',
    name: 'Lan Attendee',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: {
      status: 'verified',
      method: 'email_link',
      verified_at: '2026-11-01T00:00:00Z',
    },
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
    technical_interests: ['serverless'],
    personalization_enabled: true,
    profile: {
      occupation_status: 'working',
      school_name: null,
      cloud_experience_band: '1_3',
      job_title: 'Engineer',
      company_name: 'FCAJ',
      linkedin_url: 'https://www.linkedin.com/in/lan',
      facebook_url: 'https://www.facebook.com/lan',
      complete: true,
      missing_fields: [],
    },
    ...overrides,
  };
}

function makeRecommendedItem(
  overrides: Partial<RecommendedEventItemView> = {},
): RecommendedEventItemView {
  return {
    id: 'ev-1',
    title: 'Event Alpha',
    status: 'published',
    starts_at: '2027-02-01T09:00:00Z',
    ends_at: '2027-02-01T12:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-12-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    series: null,
    topic_tags: ['serverless'],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    reasons: [{ kind: 'profile_interest', label: 'Matches your interest: serverless' }],
    ...overrides,
  };
}

function makeAdminSummaryEvent(
  overrides: Partial<AdminEventSummaryView> = {},
): AdminEventSummaryView {
  return {
    venue_capacity_limit: 120,
    stale_pending_count: 0,
    pending_application_count: 1,
    finalized_at: null,
    id: 'ev-1',
    title: 'Cloud Meetup',
    status: 'published',
    starts_at: '2027-02-10T09:00:00Z',
    ends_at: '2027-02-10T12:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-12-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    series: null,
    topic_tags: [],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

function makeAdminEventDetail(overrides: Partial<AdminEventView> = {}): AdminEventView {
  return {
    venue_capacity_limit: 100,
    stale_pending_count: 0,
    pending_application_count: 1,
    finalized_at: null,
    rsvp_reconfirmation_enabled: false,
    rsvp_reconfirmation_lead_hours: 48,
    rsvp_reconfirmation_auto_release_enabled: false,
    rsvp_reconfirmation_deadline_hours: null,
    rsvp_reconfirmation_sent_at: null,
    id: 'ev-1',
    title: 'Cloud Architecture Summit',
    description: 'Deep dive into distributed systems.',
    selection_criteria_note: null,
    status: 'draft',
    starts_at: '2027-02-10T09:00:00Z',
    ends_at: '2027-02-10T12:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 50,
    registered_count: 0,
    seats_remaining: 50,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: null,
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
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: true,
      staff_role: null,
    },
    ...overrides,
  };
}

function makePublicEvent(overrides: Partial<EventView> = {}): EventView {
  const startsAt = new Date(Date.now() + 7 * 86_400_000).toISOString();
  const endsAt = new Date(Date.now() + 7 * 86_400_000 + 7_200_000).toISOString();
  return {
    id: 'ev-1',
    title: 'Serverless Workshop',
    description: 'Hands-on session.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: startsAt,
    ends_at: endsAt,
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall B', venue_address: 'Da Nang', online_url: null },
    capacity: 100,
    registered_count: 12,
    seats_remaining: 88,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 4,
    approved_speaker_count: 1,
    banner_version: '0',
    banner: null,
    published_at: '2026-12-01T00:00:00Z',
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
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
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

function makeRegistration(overrides: Partial<AdminRegistrationView> = {}): AdminRegistrationView {
  return {
    id: 'reg-1',
    status: 'pending',
    effective_status: 'pending',
    pending_age_seconds: 60,
    applied_at: '2026-12-01T00:00:00Z',
    registered_at: null,
    cancelled_at: null,
    applicant: {
      id: 'user-1',
      name: 'Tran Minh',
      email: 'minh@example.test',
      status: 'active',
      occupation_status: 'working',
      school_name: null,
      job_title: 'Engineer',
      company_name: 'FCAJ',
      cloud_experience_band: '1_3',
      linkedin_url: 'https://www.linkedin.com/in/minh',
      facebook_url: 'https://www.facebook.com/minh',
    },
    event: {
      id: 'ev-1',
      title: 'Cloud day',
      status: 'published',
      starts_at: new Date(Date.now() + 86_400_000).toISOString(),
      capacity: 1,
      registered_count: 1,
      seats_remaining: 0,
    },
    applicant_attendance: {
      checked_in_count: 0,
      tracked_completed_registered_count: 0,
      no_show_count: 0,
      cancelled_after_approval: 0,
      admin_revoked: 0,
    },
    application: null,
    has_checked_in: false,
    review: {
      can_approve: true,
      can_reject: true,
      can_revoke: true,
      approve_blocked_reason: null,
      reject_blocked_reason: null,
      revoke_blocked_reason: null,
    },
    active_restriction: null,
    ...overrides,
  };
}

function makeAttendeeRow(overrides: Partial<AttendeeView> = {}): AttendeeView {
  return {
    id: 'reg-1',
    status: 'pending',
    effective_status: 'pending',
    applied_at: '2026-12-01T00:00:00Z',
    registered_at: null,
    checked_in_at: null,
    check_in_method: null,
    has_checked_in: false,
    reconfirmation_status: 'not_requested',
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    attendee: {
      id: 'user-1',
      name: 'Initial Applicant',
      email: 'init@example.test',
      status: 'active',
    },
    application: null,
    review: {
      can_approve: true,
      can_reject: true,
      can_revoke: true,
      approve_blocked_reason: null,
      reject_blocked_reason: null,
      revoke_blocked_reason: null,
    },
    active_restriction: null,
    ...overrides,
  };
}

function makeNotificationSummary(eventId = 'ev-1'): NotificationSummaryView {
  return {
    event_id: eventId,
    outbox_status: null,
    outbox_attempts: null,
    fanout_cursor: null,
    fanout_upper_bound: null,
    recipients_created: null,
    total: 0,
    pending: 0,
    sending: 0,
    sent: 0,
    failed: 0,
    skipped: 0,
  };
}

beforeEach(() => {
  setCsrfToken('csrf-test');
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('Realtime & RefreshCoordinator race conditions', () => {
  it('1. RecommendedEventsSection aborts and ignores in-flight SSE reload when user changes', async () => {
    const { emitInvalidation } = captureRealtime();
    const userA = makeUser({ id: 'user-a', name: 'User A' });
    const userB = makeUser({ id: 'user-b', name: 'User B' });

    const dSilentA = createDeferred<Response>();
    const dUserB = createDeferred<Response>();
    let silentSignal: AbortSignal | undefined;
    let callNum = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((_input, init) => {
      callNum += 1;
      if (callNum === 1) {
        return Promise.resolve(
          Response.json({
            mode: 'personalized',
            personalization_enabled: true,
            has_profile_interests: true,
            data: [makeRecommendedItem({ id: 'ev-a', title: 'Alpha For User A' })],
          }),
        );
      }
      if (callNum === 2) {
        silentSignal = init?.signal ?? undefined;
        return dSilentA.promise;
      }
      return dUserB.promise;
    });

    const { rerender } = render(
      <MemoryRouter>
        <RecommendedEventsSection authReady user={userA} limit={3} />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Alpha For User A')).toBeInTheDocument();

    emitInvalidation('public:events', 'realtime.public_events');
    await waitFor(() => expect(callNum).toBe(2));

    rerender(
      <MemoryRouter>
        <RecommendedEventsSection authReady user={userB} limit={3} />
      </MemoryRouter>,
    );

    await waitFor(() => expect(callNum).toBe(3));
    expect(silentSignal?.aborted).toBe(true);

    await act(async () => {
      dUserB.resolve(
        Response.json({
          mode: 'personalized',
          personalization_enabled: true,
          has_profile_interests: true,
          data: [makeRecommendedItem({ id: 'ev-b', title: 'Beta For User B' })],
        }),
      );
      await Promise.resolve();
    });

    expect(await screen.findByText('Beta For User B')).toBeInTheDocument();

    await act(async () => {
      dSilentA.resolve(
        Response.json({
          mode: 'opted_out',
          personalization_enabled: false,
          has_profile_interests: false,
          data: [],
        }),
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(screen.getByRole('heading', { name: 'Recommended for you' })).toBeInTheDocument();
    expect(screen.getByText('Beta For User B')).toBeInTheDocument();
  });

  it('2a. EventsDiscoveryPage aborts in-flight silent reload on search change and Reload retry', async () => {
    const { emitInvalidation } = captureRealtime();
    vi.spyOn(AuthCtx, 'useOptionalAuth').mockReturnValue({
      user: null,
      loading: false,
    } as ReturnType<typeof AuthCtx.useOptionalAuth>);

    const dSilentSearch = createDeferred<Response>();
    const dCloudSearch = createDeferred<Response>();
    let silentSearchSignal: AbortSignal | undefined;
    let sawCloudRequest = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname.endsWith('/series')) {
        return Promise.resolve(Response.json({ data: [] }));
      }
      const q = url.searchParams.get('q') ?? '';
      if (q === 'cloud') {
        sawCloudRequest = true;
        return dCloudSearch.promise;
      }
      if (!silentSearchSignal && !sawCloudRequest) {
        // First call is normal page=1 load, second is silent SSE reload.
        if (init?.signal && fetchMockCallCount() > 1) {
          silentSearchSignal = init.signal;
          return dSilentSearch.promise;
        }
      }
      if (url.searchParams.get('page') === '1' && !q) {
        return Promise.resolve(
          Response.json({
            data: [makeRecommendedItem({ id: 'ev-1', title: 'Alpha Opening' })],
            meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
          }),
        );
      }
      return dSilentSearch.promise;
    });

    function fetchMockCallCount() {
      return vi.mocked(globalThis.fetch).mock.calls.filter(([u]) =>
        new URL(String(u), 'https://example.test').pathname === '/api/v1/events',
      ).length;
    }

    render(
      <MemoryRouter initialEntries={['/events']}>
        <EventsDiscoveryPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Alpha Opening')).toBeInTheDocument();

    emitInvalidation('public:events', 'realtime.public_events');
    await waitFor(() => expect(fetchMockCallCount()).toBe(2));
    silentSearchSignal = vi.mocked(globalThis.fetch).mock.calls.at(-1)?.[1]?.signal ?? undefined;

    fireEvent.change(screen.getByPlaceholderText('Search by name or location…'), {
      target: { value: 'cloud' },
    });

    await waitFor(() => expect(sawCloudRequest).toBe(true));
    expect(silentSearchSignal?.aborted).toBe(true);

    await act(async () => {
      dSilentSearch.resolve(
        Response.json({
          data: [makeRecommendedItem({ id: 'ev-stale', title: 'Wrong Stale Alpha' })],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        }),
      );
      dCloudSearch.resolve(
        Response.json({
          data: [makeRecommendedItem({ id: 'ev-cloud', title: 'Cloud Summit Live' })],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        }),
      );
      await Promise.resolve();
    });

    expect(await screen.findByText('Cloud Summit Live')).toBeInTheDocument();
    expect(screen.queryByText('Wrong Stale Alpha')).not.toBeInTheDocument();
  });

  it('2b. EventsDiscoveryPage aborts silent reload on Load more and calendar view switch', async () => {
    const { activeSubs, emitInvalidation } = captureRealtime();
    vi.spyOn(AuthCtx, 'useOptionalAuth').mockReturnValue({
      user: null,
      loading: false,
    } as ReturnType<typeof AuthCtx.useOptionalAuth>);

    const dSilent1 = createDeferred<Response>();
    const dPage2 = createDeferred<Response>();
    const dSilentCal = createDeferred<Response>();
    const eventSignals: Array<{ page: string | null; signal?: AbortSignal }> = [];
    let eventRequestNum = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/events/series') {
        return Promise.resolve(Response.json({ data: [] }));
      }
      if (url.pathname === '/api/v1/events/calendar') {
        return Promise.resolve(Response.json({ data: [] }));
      }
      if (url.pathname === '/api/v1/events') {
        eventRequestNum += 1;
        const page = url.searchParams.get('page');
        eventSignals.push({ page, signal: init?.signal ?? undefined });
        if (eventRequestNum === 1) {
          return Promise.resolve(
            Response.json({
              data: [makeRecommendedItem({ id: 'ev-p1', title: 'Page One Event' })],
              meta: { page: 1, page_size: 20, total_items: 40, total_pages: 2 },
            }),
          );
        }
        if (eventRequestNum === 2) return dSilent1.promise;
        if (page === '2') return dPage2.promise;
        return dSilentCal.promise;
      }
      return Promise.resolve(Response.json({ data: [] }));
    });

    render(
      <MemoryRouter initialEntries={['/events']}>
        <EventsDiscoveryPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Page One Event')).toBeInTheDocument();
    expect(
      Array.from(activeSubs).some((s) => s.module === 'realtime.public_events'),
    ).toBe(true);

    emitInvalidation('public:events', 'realtime.public_events');
    await waitFor(() => expect(eventRequestNum).toBe(2));

    fireEvent.click(screen.getByRole('button', { name: 'Load more events' }));
    await waitFor(() => expect(eventRequestNum).toBe(3));
    expect(eventSignals[1].signal?.aborted).toBe(true);

    await act(async () => {
      dSilent1.resolve(
        Response.json({
          data: [makeRecommendedItem({ id: 'ev-stale', title: 'Stale Overwrite' })],
          meta: { page: 1, page_size: 20, total_items: 20, total_pages: 1 },
        }),
      );
      dPage2.resolve(
        Response.json({
          data: [makeRecommendedItem({ id: 'ev-p2', title: 'Page Two Event' })],
          meta: { page: 2, page_size: 20, total_items: 40, total_pages: 2 },
        }),
      );
      await Promise.resolve();
    });

    expect(await screen.findByText('Page Two Event')).toBeInTheDocument();
    expect(screen.queryByText('Stale Overwrite')).not.toBeInTheDocument();

    emitInvalidation('public:events', 'realtime.public_events');
    await waitFor(() => expect(eventRequestNum).toBe(4));

    fireEvent.click(screen.getByRole('button', { name: /Calendar/i }));
    await waitFor(() => {
      expect(eventSignals[3].signal?.aborted).toBe(true);
      expect(
        Array.from(activeSubs).some((s) => s.module === 'realtime.public_events'),
      ).toBe(false);
    });
  });

  it('3. EventDetailPage resolves POST+SSE+Retry races without sticking Retry event details spinner', async () => {
    const { emitInvalidation } = captureRealtime();
    const user = makeUser({ id: 'user-att', name: 'Lan Attendee' });
    const baseEvent = makePublicEvent();
    const joinedEvent = makePublicEvent({
      viewer: {
        ...baseEvent.viewer!,
        attendee_participation: {
          type: 'attendee',
          status: 'pending',
          effective_status: 'pending',
          participation_id: 'part-99',
          checked_in: false,
          registration_id: 'reg-99',
          submission_id: null,
          reconfirmation_status: 'not_requested',
          reconfirmation_requested_at: null,
          reconfirmation_responded_at: null,
          reconfirmation_open_at: null,
          reconfirmation_auto_release_deadline_at: null,
          can_reconfirm: false,
        },
      },
    });

    const dPostGet1 = createDeferred<Response>();
    const dRetryGet = createDeferred<Response>();
    let posts = 0;
    let getsAfterPost = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const path = new URL(String(input), 'https://example.test').pathname;
      if (path === '/api/v1/auth/bootstrap') return Promise.resolve(new Response('{}', { status: 404 }));
      if (path === '/api/v1/me') return Promise.resolve(Response.json(user));
      if (path === '/api/v1/events/ev-1/registrations' && init?.method === 'POST') {
        posts += 1;
        return Promise.resolve(
          Response.json(
            { id: 'reg-99', status: 'pending', effective_status: 'pending', event: baseEvent },
            { status: 201 },
          ),
        );
      }
      if (path === '/api/v1/events/ev-1') {
        if (posts === 0) return Promise.resolve(Response.json(baseEvent));
        getsAfterPost += 1;
        if (getsAfterPost === 1) return dPostGet1.promise;
        if (getsAfterPost === 2) return dRetryGet.promise;
        return Promise.resolve(Response.json(joinedEvent));
      }
      return Promise.resolve(
        Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
      );
    });

    render(
      <AuthCtx.AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthCtx.AuthProvider>,
    );

    const sidebarHeading = await screen.findByRole('heading', { name: 'Event registration' });
    const aside = within(sidebarHeading.closest('aside')!);
    fireEvent.click(await aside.findByRole('button', { name: 'Apply to attend' }));
    fireEvent.change(await screen.findByLabelText(/Reason for attending/i), {
      target: { value: 'I want to learn cloud architecture and meet peers.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    expect(await screen.findByRole('region', { name: 'Application submitted' })).toBeInTheDocument();
    await waitFor(() => expect(getsAfterPost).toBe(1));

    // Resolve first GET without viewer participation so Retry event details appears.
    await act(async () => {
      dPostGet1.resolve(Response.json(baseEvent));
      await Promise.resolve();
      await Promise.resolve();
    });

    const retryBtn = await screen.findByRole('button', { name: 'Retry event details' });
    expect(retryBtn).toBeEnabled();
    fireEvent.click(retryBtn);

    await waitFor(() => expect(getsAfterPost).toBe(2));
    // Own-account + detail SSE arrives concurrently while Retry GET is in flight.
    emitInvalidation('me:registrations', 'realtime.attendee_registration');
    emitInvalidation('event:ev-1:detail', 'realtime.event_details');

    await act(async () => {
      dRetryGet.resolve(Response.json(joinedEvent));
      await Promise.resolve();
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Retry event details' })).not.toBeInTheDocument();
    });
    expect(screen.getByRole('region', { name: 'Application submitted' })).toBeInTheDocument();
  });

  it('4. AdminEventsPage subscribes to admin:registrations, keeps RemoveEventModal disabled on SSE removal, and restores focus to heading', async () => {
    const { activeSubs, emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    const ev1 = makeAdminSummaryEvent({ id: 'ev-1', title: 'Cloud Meetup' });
    const ev2 = makeAdminSummaryEvent({ id: 'ev-2', title: 'Serverless Workshop' });
    let deleteCount = 0;
    let loadCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/admin/events' && init?.method !== 'DELETE') {
        loadCount += 1;
        return Promise.resolve(
          Response.json({
            data: loadCount === 1 ? [ev1, ev2] : [ev2],
            meta: { page: 1, page_size: 20, total_items: loadCount === 1 ? 2 : 1, total_pages: 1 },
          }),
        );
      }
      if (init?.method === 'DELETE') {
        deleteCount += 1;
        return Promise.resolve(Response.json({}));
      }
      return Promise.resolve(Response.json({ data: [] }));
    });

    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route path="/admin/events" element={<AdminEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const moreBtn = await screen.findByRole('button', { name: 'More actions for Cloud Meetup' });
    expect(
      Array.from(activeSubs).some(
        (s) => s.module === 'realtime.review_queue' && s.topics.includes('admin:registrations'),
      ),
    ).toBe(true);

    fireEvent.keyDown(moreBtn, { key: 'Enter' });
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove' }));

    const dialog = await screen.findByRole('dialog');
    const removeConfirmBtn = within(dialog).getByRole('button', { name: 'Remove permanently' });
    expect(removeConfirmBtn).toBeEnabled();

    emitInvalidation('admin:registrations', 'realtime.review_queue');
    await waitFor(() => expect(loadCount).toBeGreaterThanOrEqual(2));

    expect(await within(dialog).findByText(/This event is no longer in the current list/i)).toBeInTheDocument();
    expect(removeConfirmBtn).toBeDisabled();
    fireEvent.click(removeConfirmBtn);
    expect(deleteCount).toBe(0);

    fireEvent.click(within(dialog).getByRole('button', { name: /^Keep event$/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByRole('heading', { name: 'Manage events' })).toHaveFocus();
  });

  it('5. AdminEventDetailPage avoids stuck attendeesLoading in both resolution orders and preserves Publish across stale SSE', async () => {
    const { emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    const draftEv = makeAdminEventDetail({ id: 'ev-1', status: 'draft' });
    const publishedEv = makeAdminEventDetail({
      id: 'ev-1',
      status: 'published',
      published_at: '2026-12-16T04:00:00Z',
    });

    const dSilentAtt = createDeferred<Response>();
    const dNormalAttRegistered = createDeferred<Response>();
    const dNormalAttPending2 = createDeferred<Response>();
    const dCatchupAtt = createDeferred<Response>();
    const dPublish = createDeferred<Response>();
    const dStaleDraftEvent = createDeferred<Response>();

    let eventStatus: 'draft' | 'published' = 'draft';
    let silentAttSignal: AbortSignal | undefined;
    let regCalls = 0;
    let staleDraftDispatched = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/admin/events/ev-1/publish' && init?.method === 'POST') {
        eventStatus = 'published';
        return dPublish.promise;
      }
      if (url.pathname === '/api/v1/admin/events/ev-1') {
        if (!staleDraftDispatched && eventStatus === 'draft' && init?.signal) {
          staleDraftDispatched = true;
          // Initial load succeeds synchronously; subsequent silent draft fetch defers until publish.
          if (vi.mocked(globalThis.fetch).mock.calls.filter(([u]) => String(u).endsWith('/admin/events/ev-1')).length > 1) {
            return dStaleDraftEvent.promise;
          }
        }
        return Promise.resolve(Response.json(eventStatus === 'published' ? publishedEv : draftEv));
      }
      if (url.pathname === '/api/v1/admin/events/ev-1/notification-summary') {
        return Promise.resolve(Response.json(makeNotificationSummary('ev-1')));
      }
      if (url.pathname === '/api/v1/admin/events/ev-1/registrations') {
        regCalls += 1;
        const statusParam = url.searchParams.get('status');
        if (regCalls === 1) {
          return Promise.resolve(
            Response.json({
              data: [makeAttendeeRow({ id: 'reg-init', attendee: { ...makeAttendeeRow().attendee, name: 'Initial Attendee' } })],
              meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
            }),
          );
        }
        if (regCalls === 2) {
          silentAttSignal = init?.signal ?? undefined;
          return dSilentAtt.promise;
        }
        if (regCalls === 3 && statusParam === 'pending') {
          return dNormalAttRegistered.promise;
        }
        if (regCalls === 4 && statusParam === 'registered') {
          return dNormalAttPending2.promise;
        }
        return dCatchupAtt.promise;
      }
      return Promise.resolve(
        Response.json({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } }),
      );
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Initial Attendee')).toBeInTheDocument();

    // Order A: SSE silent in flight -> status filter normal load -> resolve silent first, then normal.
    emitInvalidation('event:ev-1:registrations', 'realtime.review_queue');
    await waitFor(() => expect(regCalls).toBe(2));

    const statusSelect = screen.getByLabelText('Status');
    fireEvent.change(statusSelect, { target: { value: 'pending' } });
    await waitFor(() => expect(regCalls).toBe(3));
    expect(silentAttSignal?.aborted).toBe(true);
    expect(screen.getByText('Loading attendees...')).toBeInTheDocument();

    await act(async () => {
      dSilentAtt.resolve(
        Response.json({
          data: [makeAttendeeRow({ id: 'reg-wrong', attendee: { ...makeAttendeeRow().attendee, name: 'Stale Silent User' } })],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        }),
      );
      await Promise.resolve();
    });
    expect(screen.queryByText('Stale Silent User')).not.toBeInTheDocument();

    await act(async () => {
      dNormalAttRegistered.resolve(
        Response.json({
          data: [makeAttendeeRow({ id: 'reg-ok', status: 'pending', effective_status: 'pending', attendee: { ...makeAttendeeRow().attendee, name: 'Pending Queue User' } })],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        }),
      );
      await Promise.resolve();
    });
    await waitFor(() => expect(screen.queryByText('Loading attendees...')).not.toBeInTheDocument());
    expect(screen.getByText('Pending Queue User')).toBeInTheDocument();

    // Order B: normal in flight -> SSE queues catch-up -> normal resolves -> catch-up resolves.
    fireEvent.change(statusSelect, { target: { value: 'registered' } });
    await waitFor(() => expect(regCalls).toBe(4));
    emitInvalidation('event:ev-1:registrations', 'realtime.review_queue');

    await act(async () => {
      dNormalAttPending2.resolve(
        Response.json({
          data: [makeAttendeeRow({ id: 'reg-p2', status: 'registered', effective_status: 'registered', attendee: { ...makeAttendeeRow().attendee, name: 'Confirmed Registered User' } })],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        }),
      );
      await Promise.resolve();
    });
    await waitFor(() => expect(regCalls).toBe(5));
    await act(async () => {
      dCatchupAtt.resolve(
        Response.json({
          data: [makeAttendeeRow({ id: 'reg-p3', status: 'registered', effective_status: 'registered', attendee: { ...makeAttendeeRow().attendee, name: 'Fresh Catchup User' } })],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        }),
      );
      await Promise.resolve();
    });
    await waitFor(() => expect(screen.queryByText('Loading attendees...')).not.toBeInTheDocument());
    expect(screen.getByText('Fresh Catchup User')).toBeInTheDocument();

    // Publish mutation vs stale SSE event detail resolution preserves published state.
    emitInvalidation('event:ev-1:detail', 'realtime.event_details');
    await waitFor(() => expect(staleDraftDispatched).toBe(true));

    fireEvent.click(screen.getByRole('button', { name: /^Publish$/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Confirm publish' }));

    await act(async () => {
      dPublish.resolve(Response.json(publishedEv));
      dStaleDraftEvent.resolve(Response.json(draftEv));
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(await screen.findByRole('button', { name: 'Cancel event' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Publish$/i })).not.toBeInTheDocument();
  });

  it('6a. AdminRegistrationDetailPage scopes SSE strictly to ev-1 and blocks Reject modal after SSE status/check-in drift', async () => {
    const { activeSubs, emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    const pendingReg = makeRegistration();
    const checkedInReg = makeRegistration({
      status: 'registered',
      effective_status: 'registered',
      has_checked_in: true,
      review: {
        can_approve: false,
        can_reject: false,
        can_revoke: true,
        approve_blocked_reason: null,
        reject_blocked_reason: 'checked_in',
        revoke_blocked_reason: null,
      },
    });
    let current = pendingReg;
    let rejectPosts = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const path = new URL(String(input), 'https://example.test').pathname;
      if (path.endsWith('/reject') && init?.method === 'POST') {
        rejectPosts += 1;
        return Promise.resolve(Response.json(current));
      }
      return Promise.resolve(Response.json(current));
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <Routes>
          <Route
            path="/admin/registrations/:registrationId"
            element={<AdminRegistrationDetailPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('button', { name: 'Reject application' })).toBeInTheDocument();

    await waitFor(() => {
      const specs = Array.from(activeSubs);
      const topics = specs.flatMap((s) => s.topics);
      expect(topics).toEqual([
        'event:ev-1:registrations',
        'event:ev-1:detail',
        'event:ev-1:checkins',
      ]);
      expect(topics).not.toContain('admin:registrations');
    });

    fireEvent.click(screen.getByRole('button', { name: 'Reject application' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/Rejection reason/i), {
      target: { value: 'Duplicate registration submitted earlier.' },
    });

    current = checkedInReg;
    emitInvalidation('event:ev-1:registrations', 'realtime.review_queue');
    emitInvalidation('event:ev-1:checkins', 'realtime.checkin');

    expect(
      await within(dialog).findByText(
        /changed from "pending" to "registered" while this dialog was open/i,
      ),
    ).toBeInTheDocument();
    const confirmBtn = within(dialog).getByRole('button', { name: 'Confirm rejection' });
    expect(confirmBtn).toBeDisabled();
    fireEvent.click(confirmBtn);
    expect(rejectPosts).toBe(0);
  });

  it('6b. AdminRegistrationDetailPage resets over-limit confirmation when SSE changes capacity or registered counts', async () => {
    const { emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    let current = makeRegistration();
    const approvePayloads: Array<unknown> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const path = new URL(String(input), 'https://example.test').pathname;
      if (path.endsWith('/approve') && init?.method === 'POST') {
        approvePayloads.push(JSON.parse(String(init.body)));
        return Promise.resolve(
          Response.json(
            { error: 'confirmation_required', description: 'Exceeds target capacity.' },
            { status: 409 },
          ),
        );
      }
      return Promise.resolve(Response.json(current));
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <Routes>
          <Route
            path="/admin/registrations/:registrationId"
            element={<AdminRegistrationDetailPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByRole('button', { name: 'Approve application' }));
    await screen.findByRole('button', { name: 'Confirm approval' });
    expect(approvePayloads).toEqual([{ confirm_over_limit: false }]);

    current = makeRegistration({
      event: { ...current.event, capacity: 10, seats_remaining: 9 },
    });
    emitInvalidation('event:ev-1:detail', 'realtime.event_details');

    expect(
      await screen.findByText(
        /Event capacity, schedule, or registration status changed while waiting to confirm/i,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Confirm approval' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Approve application' })).toBeEnabled();
  });

  it('7a. AdminRegistrationsQueuePage loads page 2 concurrently with SSE without sticking spinner and prunes stale selections with notice', async () => {
    const { emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    const page1Row = makeRegistration({
      id: 'reg-p1',
      applicant: { ...makeRegistration().applicant, id: 'u0', name: 'Page One Applicant' },
    });
    const row1 = makeRegistration({
      id: 'reg-1',
      applicant: { ...makeRegistration().applicant, id: 'u1', name: 'Tran Minh' },
    });
    const row2 = makeRegistration({
      id: 'reg-2',
      applicant: { ...makeRegistration().applicant, id: 'u2', name: 'Le Hoa' },
    });

    let queueRows: AdminRegistrationView[] = [row1, row2];
    const dPage2 = createDeferred<Response>();
    let page2Started = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/admin/events') {
        return Promise.resolve(
          Response.json({
            data: [],
            meta: { page: 1, page_size: 25, total_items: 0, total_pages: 1 },
          }),
        );
      }
      if (url.pathname === '/api/v1/admin/registrations') {
        const reqPage = Number(url.searchParams.get('page') || '1');
        if (reqPage === 1) {
          return Promise.resolve(
            Response.json({
              data: [page1Row],
              meta: { page: 1, page_size: 20, total_items: 25, total_pages: 2 },
            }),
          );
        }
        if (!page2Started) {
          page2Started = true;
          return dPage2.promise;
        }
        return Promise.resolve(
          Response.json({
            data: queueRows,
            meta: { page: 2, page_size: 20, total_items: 25, total_pages: 2 },
          }),
        );
      }
      return Promise.resolve(Response.json({ data: [] }));
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <Routes>
          <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('checkbox', { name: 'Select application from Page One Applicant' }),
    ).toBeInTheDocument();

    const nextBtns = screen.getAllByRole('button', { name: 'Next' });
    fireEvent.click(nextBtns[0]);
    await waitFor(() => expect(page2Started).toBe(true));

    // Fire SSE while page 2 normal load is in flight -> catch-up waits and resolves cleanly.
    emitInvalidation('admin:registrations', 'realtime.review_queue');
    await act(async () => {
      dPage2.resolve(
        Response.json({
          data: queueRows,
          meta: { page: 2, page_size: 20, total_items: 25, total_pages: 2 },
        }),
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(
      await screen.findByRole('checkbox', { name: 'Select application from Tran Minh' }),
    ).toBeInTheDocument();
    expect(screen.getAllByText(/Page 2 of 2/i).length).toBeGreaterThan(0);

    // Select both rows, then SSE removes row2 -> selectionNotice informs admin and count updates.
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Tran Minh' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Le Hoa' }));
    expect(screen.getByRole('button', { name: 'Approve selected (2)' })).toBeEnabled();

    queueRows = [row1];
    emitInvalidation('admin:registrations', 'realtime.review_queue');

    expect(
      await screen.findByText(
        '1 selected application is no longer eligible and was removed from your selection.',
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Approve selected (1)' })).toBeEnabled();
  });

  it('7b. BatchReviewModal preserves reviewNote when 1 or all IDs disappear via SSE and resets 409 over-limit on capacity drift', async () => {
    const { emitInvalidation } = captureRealtime();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(makeUser({ role: 'admin' }));

    const row1 = makeRegistration({
      id: 'reg-1',
      applicant: { ...makeRegistration().applicant, id: 'u1', name: 'Tran Minh' },
    });
    const row2 = makeRegistration({
      id: 'reg-2',
      applicant: { ...makeRegistration().applicant, id: 'u2', name: 'Le Hoa' },
    });

    let queueRows: AdminRegistrationView[] = [row1, row2];
    const batchPayloads: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/admin/events') {
        return Promise.resolve(
          Response.json({
            data: [],
            meta: { page: 1, page_size: 25, total_items: 0, total_pages: 1 },
          }),
        );
      }
      if (url.pathname.endsWith('/batch-review') && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        batchPayloads.push(body);
        return Promise.resolve(
          Response.json(
            { error: 'confirmation_required', description: 'Exceeds target.' },
            { status: 409 },
          ),
        );
      }
      if (url.pathname === '/api/v1/admin/registrations') {
        return Promise.resolve(
          Response.json({
            data: queueRows,
            meta: { page: 1, page_size: 20, total_items: queueRows.length, total_pages: 1 },
          }),
        );
      }
      return Promise.resolve(Response.json({ data: [] }));
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <Routes>
          <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(
      await screen.findByRole('checkbox', { name: 'Select application from Tran Minh' }),
    );
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Le Hoa' }));
    fireEvent.click(screen.getByRole('button', { name: 'Reject selected (2)' }));

    const rejectDialog = await screen.findByRole('dialog');
    fireEvent.change(within(rejectDialog).getByLabelText(/Rejection reason/i), {
      target: { value: 'Cohort capacity exceeded' },
    });

    // Removing 1 row via SSE warns and disables Confirm without clearing note.
    queueRows = [row1];
    emitInvalidation('admin:registrations', 'realtime.review_queue');

    expect(
      await within(rejectDialog).findByText(
        /1 of 2 selected applications (?:is|are) no longer eligible or in this view/i,
      ),
    ).toBeInTheDocument();
    expect(within(rejectDialog).getByLabelText(/Rejection reason/i)).toHaveValue(
      'Cohort capacity exceeded',
    );
    expect(within(rejectDialog).getByRole('button', { name: 'Confirm reject (2)' })).toBeDisabled();

    // Removing ALL rows via SSE keeps dialog open, note intact, and Confirm disabled.
    queueRows = [];
    emitInvalidation('admin:registrations', 'realtime.review_queue');
    await waitFor(() => {
      expect(
        within(rejectDialog).getByText(
          /2 of 2 selected applications are no longer eligible or in this view/i,
        ),
      ).toBeInTheDocument();
    });
    expect(within(rejectDialog).getByLabelText(/Rejection reason/i)).toHaveValue(
      'Cohort capacity exceeded',
    );
    expect(within(rejectDialog).getByRole('button', { name: 'Confirm reject (2)' })).toBeDisabled();

    fireEvent.click(within(rejectDialog).getByRole('button', { name: /^Cancel$/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Batch Approve 409 confirmation_required -> capacity drift via SSE resets confirm_over_limit.
    queueRows = [row1];
    emitInvalidation('admin:registrations', 'realtime.review_queue');
    fireEvent.click(
      await screen.findByRole('checkbox', { name: 'Select application from Tran Minh' }),
    );
    fireEvent.click(screen.getByRole('button', { name: 'Approve selected (1)' }));

    const approveDialog = await screen.findByRole('dialog');
    fireEvent.click(within(approveDialog).getByRole('button', { name: 'Confirm approve (1)' }));
    await waitFor(() => expect(batchPayloads).toHaveLength(1));
    expect(batchPayloads[0].confirm_over_limit).toBeUndefined();

    queueRows = [
      { ...row1, event: { ...row1.event, capacity: 20, seats_remaining: 19 } },
    ];
    emitInvalidation('event:ev-1:detail', 'realtime.checkin');
    expect(
      await within(approveDialog).findByText(
        /Event capacity counts changed while this dialog was open/i,
      ),
    ).toBeInTheDocument();

    fireEvent.click(within(approveDialog).getByRole('button', { name: 'Confirm approve (1)' }));
    await waitFor(() => expect(batchPayloads).toHaveLength(2));
    expect(batchPayloads[1].confirm_over_limit).toBeUndefined();
  });
});
