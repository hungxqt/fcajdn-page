import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { StarRatingInput } from '../feedback/StarRatingInput';
import { AdminEventFeedbackTab } from '../feedback/AdminEventFeedbackTab';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { EventParticipationView } from '../me/EventParticipationView';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import * as adminAuth from '../admin/useSafeAuthUser';
import type { MyEventFeedbackStateView, PublicProgramItemView, UserView } from '../../types/api';

const relativeIso = (hoursOffset: number) =>
  new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

describe('Feature 5: Post-Event Feedback & Speaker Session Ratings', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('formats Feature 5 domain & contextual errors in English', () => {
    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'feedback_unavailable',
          description: '',
          errors: { reason: 'event_not_ended' },
        }),
      ),
    ).toMatch(/after the event ends/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'feedback_unavailable',
          description: '',
          errors: { reason: 'event_cancelled' },
        }),
      ),
    ).toMatch(/event was canceled/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'feedback_window_closed', description: '' }),
      ),
    ).toMatch(/deadline to submit or edit feedback has passed/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 403, code: 'feedback_ineligible', description: '' }),
      ),
    ).toMatch(/approved attendees/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 403, code: 'cannot_rate_own_session', description: '' }),
      ),
    ).toMatch(/your own/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 403, code: 'attendance_required_for_feedback', description: '' }),
      ),
    ).toMatch(/checked in/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 400,
          code: 'validation_failed',
          description: '',
          errors: { overall_rating: [{ code: 'out_of_range', message: '' }] },
        }),
      ),
    ).toMatch(/1 to 5 stars/i);
  });

  it('renders StarRatingInput as an accessible <fieldset> + <legend> radio group with keyboard navigation and visible numeric status', () => {
    let selected: number | null = null;
    const { container, rerender } = render(
      <StarRatingInput
        legend="Overall satisfaction"
        value={selected}
        onChange={(v) => {
          selected = v;
        }}
      />,
    );

    const group = screen.getByRole('group', { name: 'Overall satisfaction' });
    expect(group.tagName).toBe('FIELDSET');
    expect(screen.getByText('No rating selected')).toBeInTheDocument();

    for (let s = 1; s <= 5; s += 1) {
      expect(within(group).getByRole('radio', { name: `${s}-star` })).toBeInTheDocument();
    }

    const radio3 = within(group).getByRole('radio', { name: '3-star' });
    fireEvent.click(radio3);
    expect(selected).toBe(3);

    rerender(
      <StarRatingInput
        legend="Overall satisfaction"
        value={selected}
        onChange={(v) => {
          selected = v;
        }}
      />,
    );
    expect(screen.getByText('Selected: 3/5 stars')).toBeInTheDocument();

    // Keyboard ArrowRight advances 3 -> 4, ArrowLeft moves back
    fireEvent.keyDown(within(group).getByRole('radio', { name: '3-star' }), { key: 'ArrowRight' });
    expect(selected).toBe(4);

    rerender(
      <StarRatingInput
        legend="Overall satisfaction"
        value={selected}
        onChange={(v) => {
          selected = v;
        }}
      />,
    );
    expect(screen.getByText('Selected: 4/5 stars')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('gates EventFeedbackPanel strictly to attendee/registered after ends_at, supports ?tab=feedback deep link from the My events event view, guards double submits on API-79/80, blocks self-rating, and switches to read-only when can_submit === false', async () => {
    // 1. The event view renders "Rate event" -> /events/:id?tab=feedback only within the 30d window
    setCsrfToken('csrf-attendee');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-att',
            email: 'att@example.com',
            name: 'Attendee One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-ended-open',
                status: 'registered',
                effective_status: 'event_completed',
                registered_at: relativeIso(-72),
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: 'ev-ended',
                  title: 'Ended Rust Meetup',
                  status: 'completed',
                  starts_at: relativeIso(-5),
                  ends_at: relativeIso(-2),
                },
              },
              {
                id: 'reg-upcoming',
                status: 'registered',
                effective_status: 'registered',
                registered_at: relativeIso(-10),
                cancelled_at: null,
                can_cancel_until: relativeIso(10),
                event: {
                  id: 'ev-upcoming',
                  title: 'Upcoming Rust Meetup',
                  status: 'published',
                  starts_at: relativeIso(24),
                  ends_at: relativeIso(27),
                },
              },
              {
                id: 'reg-expired-window',
                status: 'registered',
                effective_status: 'event_completed',
                registered_at: relativeIso(-1000),
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: 'ev-old',
                  title: 'Old Meetup Over 30 Days',
                  status: 'completed',
                  starts_at: relativeIso(-24 * 45),
                  ends_at: relativeIso(-24 * 45 + 3),
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const openView = (eventId: string) =>
      render(
        <MemoryRouter initialEntries={[`/me/events/${eventId}`]}>
          <AuthProvider>
            <Routes>
              <Route path="/me/events/:eventId" element={<EventParticipationView />} />
            </Routes>
          </AuthProvider>
        </MemoryRouter>,
      );

    const endedView = openView('ev-ended');
    expect(await screen.findByRole('heading', { level: 1, name: 'Ended Rust Meetup' })).toBeInTheDocument();
    const feedbackLinks = await screen.findAllByRole('link', { name: /Rate event/i });
    expect(feedbackLinks).toHaveLength(1);
    expect(feedbackLinks[0]).toHaveAttribute('href', '/events/ev-ended?tab=feedback');
    // Past registrations intentionally omit calendar actions.
    expect(screen.queryByRole('button', { name: /Add to calendar/i })).toBeNull();
    expect(endedView.container.querySelector('[style]')).toBeNull();
    endedView.unmount();

    // Outside the 30-day window: no feedback link.
    const oldView = openView('ev-old');
    expect(await screen.findByRole('heading', { level: 1, name: 'Old Meetup Over 30 Days' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Rate event/i })).toBeNull();
    oldView.unmount();

    // Upcoming event: calendar download only, no feedback yet.
    const upcomingView = openView('ev-upcoming');
    expect(await screen.findByRole('heading', { level: 1, name: 'Upcoming Rust Meetup' })).toBeInTheDocument();
    expect(await screen.findAllByRole('button', { name: /Add to calendar/i })).toHaveLength(1);
    expect(screen.queryByRole('link', { name: /Rate event/i })).toBeNull();
    upcomingView.unmount();

    // 2. EventDetailPage visibility gating (guest, pending, upcoming -> hidden & zero API-78 calls)
    vi.restoreAllMocks();
    let myFeedbackGets = 0;
    let eventOverallPuts = 0;
    let sessionPuts = 0;
    let resolveOverallPut!: (res: Response) => void;

    let currentViewer: {
      participation: {
        type: 'attendee' | 'speaker';
        status: string;
        registration_id: string | null;
        submission_id: string | null;
      } | null;
      can_manage: boolean;
    } | null = null;
    let currentEventStatus: 'published' | 'completed' = 'published';
    let currentEndsAt = relativeIso(5); // upcoming initially
    let canSubmitState = true;

    const programData: PublicProgramItemView[] = [
      {
        submission_id: 'sub-rate-1',
        topic_title: 'Lock Ordering in Loco',
        topic_description: 'Preventing deadlocks.',
        tags: ['postgres'],
        estimated_duration_minutes: 40,
        session_starts_at: null,
        session_ends_at: null,
        session_room: null,
        display_order: 1,
        shared_slide: null,
        recording_url: null,
        repo_url: null,
        co_speakers: [],
        speaker: {
          id: 'u-other-spk',
          name: 'Trần Diễn Giả',
          headline: null,
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
          has_portfolio: false,
        },
      },
      {
        submission_id: 'sub-own-talk',
        topic_title: 'Self Talk Edge Case',
        topic_description: null,
        tags: [],
        estimated_duration_minutes: 20,
        session_starts_at: null,
        session_ends_at: null,
        session_room: null,
        display_order: 2,
        shared_slide: null,
        recording_url: null,
        repo_url: null,
        co_speakers: [],
        speaker: {
          id: 'u-att',
          name: 'Attendee One',
          headline: null,
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
          has_portfolio: false,
        },
      },
    ];

    let feedbackState: MyEventFeedbackStateView = {
      event_id: 'ev-fb',
      can_submit: true,
      unavailable_reason: null,
      opens_at: relativeIso(-1),
      closes_at: relativeIso(24 * 29),
      event_feedback: null,
      session_feedbacks: {},
    };

    const eventPayloads: unknown[] = [];
    const sessionPayloads: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              id: 'u-att',
              email: 'att@example.com',
              name: 'Attendee One',
              role: 'user',
              status: 'active',
              email_verified: true,
              created_at: '2026-01-01T00:00:00Z',
            }),
            { status: 200 },
          ),
        );
      }
      if (url === '/api/v1/events/ev-fb') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              id: 'ev-fb',
              title: 'Vietnam Rust Day',
              description: 'Post-event feedback test.',
              status: currentEventStatus,
              starts_at: relativeIso(-4),
              ends_at: currentEndsAt,
              timezone: 'Asia/Ho_Chi_Minh',
              location: { type: 'in_person', venue_name: 'Hall A', venue_address: null, online_url: null },
              capacity: 100,
              registered_count: 50,
              seats_remaining: 50,
              registration_closes_at: null,
              speaker_application_window: { enabled: false, closes_at: null, is_open: false },
              speaker_materials_closes_at: null,
              max_speakers: null,
              approved_speaker_count: 2,
              published_at: relativeIso(-100),
              cancelled_at: null,
              cancellation_reason: null,
              created_at: relativeIso(-100),
              updated_at: relativeIso(-5),
              viewer: currentViewer,
            }),
            { status: 200 },
          ),
        );
      }
      if (url.startsWith('/api/v1/events/ev-fb/program') && (!init?.method || init.method === 'GET')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              data: programData,
              meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
            }),
            { status: 200 },
          ),
        );
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_pages: 0, total_items: 0 } }),
            { status: 200 },
          ),
        );
      }
      if (url === '/api/v1/events/ev-fb/my-feedback' && (!init?.method || init.method === 'GET')) {
        myFeedbackGets += 1;
        return Promise.resolve(
          new Response(
            JSON.stringify({
              ...feedbackState,
              can_submit: canSubmitState,
              unavailable_reason: canSubmitState ? null : 'window_closed',
            }),
            { status: 200 },
          ),
        );
      }
      if (url === '/api/v1/events/ev-fb/my-feedback' && init?.method === 'PUT') {
        eventOverallPuts += 1;
        eventPayloads.push(JSON.parse(String(init.body)));
        return new Promise<Response>((resolve) => {
          resolveOverallPut = resolve;
        });
      }
      if (
        url === '/api/v1/events/ev-fb/program/sub-rate-1/my-feedback' &&
        init?.method === 'PUT'
      ) {
        sessionPuts += 1;
        const body = JSON.parse(String(init.body)) as { rating: number; comment: string | null };
        sessionPayloads.push(body);
        const saved = {
          id: 'sfb-1',
          submission_id: 'sub-rate-1',
          rating: body.rating,
          comment: body.comment,
          created_at: relativeIso(0),
          updated_at: relativeIso(0),
        };
        feedbackState = {
          ...feedbackState,
          session_feedbacks: { 'sub-rate-1': saved },
        };
        return Promise.resolve(new Response(JSON.stringify(saved), { status: 201 }));
      }
      return Promise.resolve(new Response('{}', { status: 404 }));
    });

    // 2a. Guest on completed event -> hidden
    clearCsrfToken();
    currentEventStatus = 'completed';
    currentEndsAt = relativeIso(-1);
    currentViewer = null;
    const guestRender = render(
      <MemoryRouter initialEntries={['/events/ev-fb']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Vietnam Rust Day')).toBeInTheDocument();
    expect(screen.queryByText(/Event & session feedback/i)).not.toBeInTheDocument();
    expect(myFeedbackGets).toBe(0);
    guestRender.unmount();

    // 2b. Signed-in pending / upcoming -> hidden
    setCsrfToken('csrf-attendee');
    for (const st of ['pending'] as const) {
      currentViewer = {
        can_manage: false,
        participation: { type: 'attendee', status: st, registration_id: 'r-1', submission_id: null },
      };
      const ineligibleRender = render(
        <MemoryRouter initialEntries={['/events/ev-fb']}>
          <AuthProvider>
            <Routes>
              <Route path="/events/:eventId" element={<EventDetailPage />} />
            </Routes>
          </AuthProvider>
        </MemoryRouter>,
      );
      expect(await screen.findByText('Vietnam Rust Day')).toBeInTheDocument();
      expect(screen.queryByText(/Event & session feedback/i)).not.toBeInTheDocument();
      expect(myFeedbackGets).toBe(0);
      ineligibleRender.unmount();
    }

    currentViewer = {
      can_manage: false,
      participation: { type: 'attendee', status: 'registered', registration_id: 'r-ok', submission_id: null },
    };
    currentEventStatus = 'published';
    currentEndsAt = relativeIso(3); // Still ongoing/upcoming -> hidden
    const upcomingRender = render(
      <MemoryRouter initialEntries={['/events/ev-fb']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Vietnam Rust Day')).toBeInTheDocument();
    expect(screen.queryByText(/Event & session feedback/i)).not.toBeInTheDocument();
    expect(myFeedbackGets).toBe(0);
    upcomingRender.unmount();

    // 2c. Confirmed attendee right after ends_at (even while status === 'published' before cron runs!) via ?tab=feedback
    currentEndsAt = relativeIso(-0.5);
    const activeRender = render(
      <MemoryRouter initialEntries={['/events/ev-fb?tab=feedback']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /Event & session feedback/i }),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to event' })).toHaveAttribute('href', '/events/ev-fb');
    // The event is over: nothing is left to add to a calendar.
    expect(screen.queryByRole('button', { name: /Add to calendar/i })).toBeNull();

    // Self-rating session is blocked in UI
    expect(
      await screen.findByText(/You are the speaker for this session, so you cannot rate it/i),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        /Comments on each session are sent anonymously to the speaker and are visible to organizers/i,
      ),
    ).toBeInTheDocument();

    // Overall feedback (API-79) with synchronous double-submit protection
    const overallGroup = screen.getByRole('group', { name: 'Overall satisfaction with the event' });
    fireEvent.click(within(overallGroup).getByRole('radio', { name: '5-star' }));
    fireEvent.change(screen.getByLabelText(/Event comment/i), {
      target: { value: '  Nội dung thực chiến rất chất lượng!  ' },
    });

    const submitOverallBtn = screen.getByRole('button', { name: 'Submit feedback' });
    fireEvent.click(submitOverallBtn);
    fireEvent.click(submitOverallBtn);
    expect(eventOverallPuts).toBe(1);
    expect(submitOverallBtn).toBeDisabled();

    const savedOverall = {
      id: 'efb-1',
      overall_rating: 5,
      comment: 'Nội dung thực chiến rất chất lượng!',
      created_at: relativeIso(0),
      updated_at: relativeIso(0),
    };
    feedbackState = { ...feedbackState, event_feedback: savedOverall };
    resolveOverallPut(new Response(JSON.stringify(savedOverall), { status: 201 }));

    expect(await screen.findByRole('button', { name: 'Update feedback' })).toBeInTheDocument();
    expect(eventPayloads).toEqual([
      { overall_rating: 5, comment: 'Nội dung thực chiến rất chất lượng!' },
    ]);

    // Session feedback (API-80)
    const sessionGroup = screen.getByRole('group', { name: 'Session rating: Lock Ordering in Loco' });
    fireEvent.click(within(sessionGroup).getByRole('radio', { name: '4-star' }));
    fireEvent.change(screen.getByLabelText(/Comment on session "Lock Ordering in Loco"/i), {
      target: { value: 'Giải thích FOR SHARE rất rõ ràng.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Submit session rating' }));

    await waitFor(() => {
      expect(sessionPuts).toBe(1);
    });
    expect(sessionPayloads).toEqual([
      { rating: 4, comment: 'Giải thích FOR SHARE rất rõ ràng.' },
    ]);
    expect(await screen.findByRole('button', { name: 'Update session rating' })).toBeInTheDocument();
    expect(activeRender.container.querySelector('[style]')).toBeNull();
    activeRender.unmount();

    // 2d. Read-only mode when can_submit === false (after 30-day window closes)
    canSubmitState = false;
    const readOnlyRender = render(
      <MemoryRouter initialEntries={['/events/ev-fb?tab=feedback']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('View only')).toBeInTheDocument();
    expect(screen.getByText(/Rated: 5\/5 stars/i)).toBeInTheDocument();
    expect(screen.getByText('Nội dung thực chiến rất chất lượng!')).toBeInTheDocument();
    expect(screen.getByText('Giải thích FOR SHARE rất rõ ràng.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Update feedback/i })).not.toBeInTheDocument();
    expect(readOnlyRender.container.querySelector('[style]')).toBeNull();
  });

  it('renders SpeakerFeedbackSummaryCard (API-81) on MySubmissionDetailPage with CSP-safe <progress> bars, empty/threshold states, and strictly anonymized comments', async () => {
    setCsrfToken('csrf-speaker');
    let summaryPayload: import('../../types/api').SpeakerOwnFeedbackSummaryView = {
      submission_id: 'sub-spk-1',
      available: true,
      viewer_role: 'speaker',
      rating_count: 12,
      average_rating: 4.67,
      distribution: { '1': 0, '2': 0, '3': 1, '4': 2, '5': 9 },
      min_responses_threshold: 3,
      comments_visible: true,
      comments_suppressed_reason: null,
      comments: [
        { rating: 5, comment: 'Ví dụ thực tế về lock ordering rất dễ hiểu!' },
        { rating: 4, comment: 'Mong có thêm phần demo EXPLAIN ANALYZE.' },
      ],
      talk_context: {
        event_id: 'ev-done',
        event_title: 'Completed Systems Conf',
        event_starts_at: relativeIso(-10),
        event_ends_at: relativeIso(-6),
        event_timezone: 'Asia/Ho_Chi_Minh',
        series_title: null,
        location_display: 'Da Nang',
        topic_title: 'Zero-Downtime Migrations in PostgreSQL 17',
        primary_speaker_name: 'Speaker An',
        co_speaker_names: [],
        session_starts_at: relativeIso(-9),
        session_ends_at: relativeIso(-8),
        session_room: 'Hội trường A',
      },
      session_metrics: {
        rating_count: 12,
        average_rating: 4.67,
        distribution: { '1': 0, '2': 0, '3': 1, '4': 2, '5': 9 },
        qa_questions_count: 4,
        qa_answered_count: 3,
        response_rate_of_event_check_ins_pct: 50.0,
      },
      event_metrics: {
        confirmed_attendee_count: 42,
        checked_in_attendee_count: 24,
        overall_rating_count: 18,
        overall_average_rating: 4.5,
        total_qa_questions_count: 9,
      },
      generated_at: relativeIso(-1),
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-spk',
            email: 'speaker@example.com',
            name: 'Speaker An',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-spk-1') {
        return new Response(
          JSON.stringify({
            id: 'sub-spk-1',
            participation_id: 'part-spk-1',
            event: {
              id: 'ev-done',
              title: 'Completed Systems Conf',
              status: 'completed',
              starts_at: relativeIso(-10),
              ends_at: relativeIso(-6),
            },
            topic_title: 'Zero-Downtime Migrations in PostgreSQL 17',
            topic_description: 'Deep dive.',
            speaker_bio: 'DBA',
            tags: ['postgresql'],
            estimated_duration_minutes: 45,
            notes_to_admin: null,
            status: 'approved',
            effective_status: 'event_completed',
            review_note: null,
            can_edit: false,
            can_manage_files: false,
            file: null,
            session_starts_at: relativeIso(-9),
            session_ends_at: relativeIso(-8),
            session_room: 'Hội trường A',
            speaker_share_slides: true,
            admin_share_slides_approved: false,
            submitted_at: relativeIso(-200),
            reviewed_at: relativeIso(-150),
            updated_at: relativeIso(-100),
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-done') {
        return new Response(
          JSON.stringify({
            id: 'ev-done',
            ends_at: relativeIso(-6),
            speaker_materials_closes_at: null,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-spk-1/feedback-summary') {
        return new Response(JSON.stringify(summaryPayload), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const populatedRender = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-spk-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /Anonymous feedback from attendees/i }),
    ).toBeInTheDocument();
    // Preserves Stage 1 slide-sharing card
    expect(screen.getByText('Share slides with attendees')).toBeInTheDocument();

    expect(await screen.findByText('4.67 / 5')).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText('Ví dụ thực tế về lock ordering rất dễ hiểu!')).toBeInTheDocument();
    expect(screen.getByText('Mong có thêm phần demo EXPLAIN ANALYZE.')).toBeInTheDocument();

    // Native <progress> elements for 1..5 distribution, zero inline styles
    const progressBars = populatedRender.container.querySelectorAll('progress.feedback-progress');
    expect(progressBars).toHaveLength(5);
    expect(populatedRender.container.querySelector('[style]')).toBeNull();
    populatedRender.unmount();

    // Threshold hidden comments state (comments_visible === false)
    summaryPayload = {
      ...summaryPayload,
      rating_count: 1,
      average_rating: 5,
      distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 1 },
      comments_visible: false,
      comments_suppressed_reason: 'below_anonymity_threshold',
      comments: [],
      session_metrics: {
        ...summaryPayload.session_metrics,
        rating_count: 1,
        average_rating: 5,
        distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 1 },
      },
    };
    const thresholdRender = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-spk-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('5.00 / 5')).toBeInTheDocument();
    expect(
      screen.getByText(/Written comments stay hidden until enough feedback has been received/i),
    ).toBeInTheDocument();
    expect(thresholdRender.container.querySelector('[style]')).toBeNull();
    thresholdRender.unmount();

    // Empty state when rating_count === 0
    summaryPayload = {
      ...summaryPayload,
      rating_count: 0,
      average_rating: null,
      distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 0 },
      comments_visible: false,
      comments_suppressed_reason: 'below_anonymity_threshold',
      comments: [],
      session_metrics: {
        ...summaryPayload.session_metrics,
        rating_count: 0,
        average_rating: null,
        distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 0 },
      },
    };
    const emptyRender = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-spk-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(
      await screen.findByText('No ratings for this talk yet'),
    ).toBeInTheDocument();
    expect(emptyRender.container.querySelector('[style]')).toBeNull();
  });

  it.each([0, 1])('shows the appropriate empty state with %i session rating(s) and no event ratings', async (sessionRatingCount) => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const body = String(input).endsWith('/feedback-summary')
        ? {
            event_id: 'ev-adm-fb',
            registered_attendee_count: 35,
            overall: {
              rating_count: 0,
              average_rating: null,
              distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 0 },
            },
            sessions: [{
              submission_id: 'sub-a',
              topic_title: 'Workshop',
              speaker_name: 'Speaker',
              rating_count: sessionRatingCount,
              average_rating: sessionRatingCount ? 5 : null,
            }],
          }
        : { data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 0 } };
      return new Response(JSON.stringify(body), { status: 200 });
    });

    render(
      <MemoryRouter>
        <AdminEventFeedbackTab eventId="ev-adm-fb" eventStatus="completed" />
      </MemoryRouter>,
    );

    if (sessionRatingCount === 0) {
      expect(await screen.findByText('No feedback yet')).toBeInTheDocument();
      expect(screen.queryByRole('progressbar')).toBeNull();
      expect(screen.queryByLabelText('Feedback scope')).toBeNull();
      expect(screen.queryByText(/Try changing the scope/)).toBeNull();
    } else {
      expect(await screen.findByText('No matching feedback')).toBeInTheDocument();
      expect(screen.getByText('Workshop')).toBeInTheDocument();
      expect(screen.queryByRole('progressbar')).toBeNull();
      fireEvent.change(screen.getByLabelText('Feedback scope'), { target: { value: 'sessions' } });
      expect(screen.getByLabelText('Filter by session')).toBeEnabled();
    }
  });

  it('renders AdminEventFeedbackTab on AdminEventDetailPage (API-82 summary + API-83 scope/session/rating filters & pagination)', async () => {
    setCsrfToken('csrf-admin');
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    const feedbackQueries: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-adm-fb' || url === '/api/v1/admin/events/ev-adm-fb') {
        return new Response(
          JSON.stringify({
            id: 'ev-adm-fb',
            title: 'Rust & Postgres Summit',
            description: 'Summit',
            status: 'completed',
            starts_at: relativeIso(-12),
            ends_at: relativeIso(-8),
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'in_person', venue_name: 'Main Hall', venue_address: null, online_url: null },
            capacity: 60,
            registered_count: 40,
            seats_remaining: 20,
            registration_closes_at: null,
            speaker_application_window: { enabled: false, closes_at: null, is_open: false },
            speaker_materials_closes_at: null,
            max_speakers: null,
            approved_speaker_count: 2,
            published_at: relativeIso(-100),
            cancelled_at: null,
            cancellation_reason: null,
            created_at: relativeIso(-100),
            updated_at: relativeIso(-8),
            viewer: null,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-adm-fb/notification-summary')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-adm-fb',
            outbox_status: 'sent',
            outbox_attempts: 1,
            fanout_cursor: null,
            fanout_upper_bound: null,
            recipients_created: 40,
            total: 40,
            pending: 0,
            sending: 0,
            sent: 40,
            failed: 0,
            skipped: 0,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-adm-fb/registrations')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-adm-fb/feedback-summary') {
        return new Response(
          JSON.stringify({
            event_id: 'ev-adm-fb',
            registered_attendee_count: 40,
            overall: {
              rating_count: 18,
              average_rating: 4.56,
              distribution: { '1': 0, '2': 1, '3': 1, '4': 3, '5': 13 },
            },
            sessions: [
              {
                submission_id: 'sub-a',
                topic_title: 'Zero-Downtime Migrations',
                speaker_name: 'Nguyễn An',
                speaker_profile_id: 'u-spk-a',
                rating_count: 12,
                average_rating: 4.67,
              },
              {
                submission_id: 'sub-b',
                topic_title: 'Unrated Lightning Talk',
                speaker_name: 'Lê Bình',
                rating_count: 0,
                average_rating: null,
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-adm-fb/feedback')) {
        feedbackQueries.push(url);
        const parsed = new URL(url, 'https://example.test');
        const scope = parsed.searchParams.get('scope') ?? 'event';
        const page = Number(parsed.searchParams.get('page') ?? '1');

        if (scope === 'sessions') {
          return new Response(
            JSON.stringify({
              data: [
                {
                  id: 'sfb-row-1',
                  scope: 'sessions',
                  rating: 4,
                  comment: 'Bài trình bày chi tiết.',
                  submission: {
                    id: 'sub-a',
                    topic_title: 'Zero-Downtime Migrations',
                    speaker_name: 'Nguyễn An',
                    speaker_profile_id: 'u-spk-a',
                  },
                  attendee: { id: 'u-att-9', name: 'Phạm Người Nghe' },
                  created_at: '2026-11-12T10:00:00Z',
                  updated_at: '2026-11-12T10:00:00Z',
                },
              ],
              meta: { page, page_size: 20, total_pages: 1, total_items: 1 },
            }),
            { status: 200 },
          );
        }

        return new Response(
          JSON.stringify({
            data: [
              {
                id: `efb-row-${page}`,
                scope: 'event',
                rating: 5,
                comment: `Tổ chức rất chu đáo (trang ${page}).`,
                submission: null,
                attendee: { id: 'u-att-1', name: 'Hoàng Tham Dự' },
                created_at: '2026-11-12T09:00:00Z',
                updated_at: '2026-11-12T09:00:00Z',
              },
            ],
            meta: { page, page_size: 20, total_pages: 2, total_items: 21 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-adm-fb']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const feedbackTab = await screen.findByRole('tab', { name: 'Feedback' });
    fireEvent.click(feedbackTab);

    // Summary stats (API-82)
    expect(await screen.findByText('18 / 40')).toBeInTheDocument();
    expect(screen.getByText(/45% of confirmed attendees/i)).toBeInTheDocument();
    expect(screen.getByText('4.56 / 5')).toBeInTheDocument();
    expect(screen.getByText('Zero-Downtime Migrations')).toBeInTheDocument();
    expect(screen.getByText('No ratings yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Nguyễn An' })).toHaveAttribute('href', '/admin/users/u-spk-a');
    expect(screen.queryByRole('link', { name: 'Lê Bình' })).toBeNull();

    // Paginated list (API-83) page 1 -> page 2
    expect(await screen.findByText('Tổ chức rất chu đáo (trang 1).')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Hoàng Tham Dự' })).toHaveAttribute(
      'href',
      '/admin/users/u-att-1',
    );

    const pagers = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(pagers).toHaveLength(2);
    const [top, bottom] = pagers;
    const comment = screen.getByText('Tổ chức rất chu đáo (trang 1).');
    expect(top.compareDocumentPosition(comment) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(comment.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(feedbackQueries[0]).toContain('page_size=10');
    const focusTarget = screen.getByRole('group', { name: 'Top pagination, page 1 of 2' });
    const scrollIntoView = vi.fn();
    Object.defineProperty(focusTarget, 'scrollIntoView', { value: scrollIntoView });
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(focusTarget).not.toHaveFocus();
    expect(scrollIntoView).not.toHaveBeenCalled();
    expect(await screen.findByText('Tổ chức rất chu đáo (trang 2).')).toBeInTheDocument();
    expect(top).toHaveTextContent('Page 2 of 2');
    expect(bottom).toHaveTextContent('Page 2 of 2');
    expect(focusTarget).toHaveAccessibleName('Top pagination, page 2 of 2');
    expect(focusTarget).toHaveFocus();
    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });
    fireEvent.click(within(top).getByRole('button', { name: 'Previous' }));
    await screen.findByText('Tổ chức rất chu đáo (trang 1).');

    // Switching scope to 'sessions' resets page to 1 and reveals session selector
    fireEvent.change(screen.getByLabelText('Feedback scope'), {
      target: { value: 'sessions' },
    });
    const sessionComment = await screen.findByText('Bài trình bày chi tiết.');
    expect(sessionComment).toBeInTheDocument();
    expect(within(sessionComment.closest('li')!).getByRole('link', { name: 'Nguyễn An' })).toHaveAttribute('href', '/admin/users/u-spk-a');
    expect(
      feedbackQueries.some((q) => q.includes('scope=sessions') && q.includes('page=1')),
    ).toBe(true);

    // Filter by specific session & star rating
    fireEvent.change(screen.getByLabelText('Filter by session'), {
      target: { value: 'sub-a' },
    });
    fireEvent.change(screen.getByLabelText('Filter by star rating'), {
      target: { value: '4' },
    });

    await waitFor(() => {
      expect(
        feedbackQueries.some(
          (q) =>
            q.includes('scope=sessions') &&
            q.includes('submission_id=sub-a') &&
            q.includes('rating=4') &&
            q.includes('page=1'),
        ),
      ).toBe(true);
    });

    expect(container.querySelectorAll('progress.feedback-progress')).toHaveLength(5);
    expect(container.querySelector('[style]')).toBeNull();
  });
});
