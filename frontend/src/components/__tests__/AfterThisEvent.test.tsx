import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { EmailNotificationSettings } from '../account/EmailNotificationSettings';
import { UnsubscribePage } from '../../pages/public/UnsubscribePage';
import { AfterThisEventSection } from '../events/AfterThisEventSection';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventView, PublicProgramItemView, UserView, ViewerParticipationView } from '../../types/api';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

function relativeIso(daysOffset: number): string {
  return new Date(Date.now() + daysOffset * 24 * 60 * 60 * 1000).toISOString();
}

function buildUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-attendee-1',
    email: 'member@example.test',
    name: 'Minh Nguyen',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: relativeIso(-60),
    email_ownership: { status: 'proven', verified_at: relativeIso(-30) },
    verification: {
      status: 'verified',
      method: 'email_link',
      verified_at: relativeIso(-30),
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
    technical_interests: [],
    personalization_enabled: true,
    profile: {
      occupation_status: 'working',
      school_name: null,
      cloud_experience_band: '1_3',
      job_title: 'Cloud Engineer',
      company_name: 'FCAJ',
      linkedin_url: null,
      facebook_url: null,
      complete: true,
      missing_fields: [],
    },
    ...overrides,
  };
}

function buildCompletedEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-after-1',
    title: 'Da Nang Cloud Meetup Post-Event',
    description: 'Deep dive into serverless & Rust.',
    selection_criteria_note: null,
    status: 'completed',
    starts_at: relativeIso(-2),
    ends_at: relativeIso(-1),
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'hybrid',
      venue_name: 'Hall A',
      venue_address: '100 Le Loi, Da Nang',
      online_url: null,
    },
    capacity: 100,
    registered_count: 80,
    seats_remaining: 20,
    registration_opens_at: relativeIso(-20),
    registration_closes_at: relativeIso(-3),
    registration_window: { is_open: false, opens_at: null, closes_at: null },
    speaker_application_window: {
      enabled: true,
      is_open: false,
      closes_at: null,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 2,
    banner_version: '0',
    banner: null,
    published_at: relativeIso(-21),
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: true,
    has_recording: true,
    recap_markdown: '### Summary\nThank you all for joining us.',
    recording_url: 'https://video.example.test/event-keynote',
    series: null,
    topic_tags: ['cloud', 'rust'],
    qa_enabled: true,
    qa_require_check_in: true,
    networking_directory_enabled: true,
    live_engagement_enabled: true,
    intake_questions: [],
    created_at: relativeIso(-30),
    updated_at: relativeIso(-1),
    viewer: {
      participation: {
        type: 'attendee',
        status: 'registered',
        effective_status: 'registered',
        participation_id: 'part-att-1',
        checked_in: true,
        registration_id: 'reg-att-1',
        submission_id: null,
        reconfirmation_status: 'not_requested',
        reconfirmation_requested_at: null,
        reconfirmation_responded_at: null,
        reconfirmation_open_at: null,
        reconfirmation_auto_release_deadline_at: null,
        can_reconfirm: false,
      },
      attendee_participation: {
        type: 'attendee',
        status: 'registered',
        effective_status: 'registered',
        participation_id: 'part-att-1',
        checked_in: true,
        registration_id: 'reg-att-1',
        submission_id: null,
        reconfirmation_status: 'not_requested',
        reconfirmation_requested_at: null,
        reconfirmation_responded_at: null,
        reconfirmation_open_at: null,
        reconfirmation_auto_release_deadline_at: null,
        can_reconfirm: false,
      },
      speaker_participation: null,
      co_speaker_participation: {
        type: 'co_speaker',
        status: 'approved',
        effective_status: 'approved',
        participation_id: 'part-cospk-1',
        checked_in: false,
        registration_id: null,
        submission_id: 'sub-own-1',
        reconfirmation_status: null,
        reconfirmation_requested_at: null,
        reconfirmation_responded_at: null,
        reconfirmation_open_at: null,
        reconfirmation_auto_release_deadline_at: null,
        can_reconfirm: false,
      },
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    },
    ...overrides,
  };
}

const PROGRAM_ITEMS: PublicProgramItemView[] = [
  {
    submission_id: 'sub-own-1',
    topic_title: 'Lock Ordering with Co-Speakers',
    topic_description: null,
    tags: ['rust'],
    estimated_duration_minutes: 30,
    session_starts_at: relativeIso(-2),
    session_ends_at: relativeIso(-2),
    session_room: 'Hall A',
    display_order: 1,
    speaker: {
      id: 'spk-primary-1',
      name: 'Lan Primary',
      headline: null,
      bio: null,
      avatar_url: null,
      github_url: null,
      linkedin_url: null,
      website_url: null,
      has_portfolio: true,
    },
    co_speakers: [
      {
        id: 'user-attendee-1',
        name: 'Minh Nguyen',
        headline: null,
        bio: null,
        avatar_url: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
        has_portfolio: true,
      },
    ],
    shared_slide: {
      original_filename: 'lock-ordering-slides.pdf',
      file_kind: 'pdf',
      size_bytes: 2_097_152,
      can_download: true,
    },
    recording_url: 'https://video.example.test/talk-1',
    repo_url: 'https://github.com/example/lock-ordering',
  },
  {
    submission_id: 'sub-other-2',
    topic_title: 'Deploying Loco on AWS',
    topic_description: null,
    tags: ['aws'],
    estimated_duration_minutes: 30,
    session_starts_at: relativeIso(-2),
    session_ends_at: relativeIso(-2),
    session_room: 'Hall A',
    display_order: 2,
    speaker: {
      id: 'spk-other-2',
      name: 'Hoa Speaker',
      headline: null,
      bio: null,
      avatar_url: null,
      github_url: null,
      linkedin_url: null,
      website_url: null,
      has_portfolio: false,
    },
    co_speakers: [],
    shared_slide: null,
    recording_url: 'https://video.example.test/talk-2',
    repo_url: null,
  },
];

describe('After this event & Post-event engagement UI', () => {
  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  beforeEach(() => {
    setCsrfToken('csrf-test');
  });

  const visitorViewer = {
    participation: null,
    attendee_participation: null,
    speaker_participation: null,
    co_speaker_participation: null,
    self_service_restricted: false,
    restriction: null,
    can_manage: false,
    staff_role: null,
  };

  function attendeePart(overrides: Partial<ViewerParticipationView> = {}): ViewerParticipationView {
    return {
      type: 'attendee',
      status: 'registered',
      effective_status: 'registered',
      participation_id: 'part-att-1',
      checked_in: true,
      registration_id: 'reg-att-1',
      submission_id: null,
      reconfirmation_status: 'not_requested',
      reconfirmation_requested_at: null,
      reconfirmation_responded_at: null,
      reconfirmation_open_at: null,
      reconfirmation_auto_release_deadline_at: null,
      can_reconfirm: false,
      ...overrides,
    };
  }

  function renderSection(event: EventView, extra: Partial<Parameters<typeof AfterThisEventSection>[0]> = {}) {
    return render(
      <MemoryRouter initialEntries={[`/events/${event.id}`]}>
        <AuthProvider>
          <Routes>
            <Route
              path="/events/:eventId"
              element={
                <AfterThisEventSection
                  event={event}
                  program={{ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }}
                  programLoading={false}
                  programError={null}
                  onRetryProgram={() => undefined}
                  canAccessFeedback
                  nowMs={Date.now()}
                  eventPath={`/events/${event.id}`}
                  {...extra}
                />
              }
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
  }

  it('shows materials and the participation rows for a checked-in attendee who is also a co-speaker', async () => {
    const windowOpenSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    let recapExists = false;

    const currentUser = buildUser();
    const completedEvent = buildCompletedEvent();

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(currentUser);
      if (url === '/api/v1/events/ev-after-1') return jsonResponse(completedEvent);
      if (url.startsWith('/api/v1/events/ev-after-1/program?')) {
        return jsonResponse({
          data: PROGRAM_ITEMS,
          meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 },
        });
      }
      if (url.startsWith('/api/v1/events/ev-after-1/agenda')) return jsonResponse({ data: [] });
      if (url.startsWith('/api/v1/events/ev-after-1/announcements')) {
        return jsonResponse({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
      }
      if (url === '/api/v1/events/ev-after-1/reactions') {
        return jsonResponse({ event_id: 'ev-after-1', total_count: 0, counts: {}, viewer_reaction: null });
      }
      if (url.startsWith('/api/v1/events/ev-after-1/questions')) {
        return jsonResponse({ data: [], meta: { page: 1, page_size: 50, total_items: 0, total_pages: 1 } });
      }
      if (url === '/api/v1/events/ev-after-1/presence') {
        return jsonResponse({ event_id: 'ev-after-1', active_count: 1, typing_count: 0 });
      }
      if (url === '/api/v1/events/ev-after-1/presence/heartbeat') return jsonResponse({}, 200);
      if (url === '/api/v1/me/ui-hints') return jsonResponse({ dismissed_keys: [] });
      if (url === '/api/v1/events/ev-after-1/program/sub-own-1/slides/download-url') {
        return jsonResponse({
          url: 'https://minio.example.test/slides.pdf?X-Amz-Signature=ok',
          download_url: 'https://minio.example.test/slides.pdf?X-Amz-Signature=ok',
          expires_at: relativeIso(1),
        });
      }
      if (url === '/api/v1/events/ev-after-1/my-feedback') {
        return jsonResponse({
          event_id: 'ev-after-1',
          can_submit: true,
          unavailable_reason: null,
          opens_at: completedEvent.ends_at,
          closes_at: relativeIso(29),
          event_feedback: {
            id: 'efb-1',
            overall_rating: 5,
            comment: 'Great event!',
            created_at: relativeIso(0),
            updated_at: relativeIso(0),
          },
          session_feedbacks: {},
        });
      }
      if (url === '/api/v1/events/ev-after-1/me/recap' && init?.method === 'POST') {
        recapExists = true;
        return jsonResponse({
          id: 'recap-1',
          event_id: 'ev-after-1',
          event_title: completedEvent.title,
          generated_at: relativeIso(0),
          summary: {
            role_summary: 'Checked-in attendee & Co-speaker',
            checked_in: true,
            checked_in_at: relativeIso(-2),
            feedback_submitted: true,
            certificate_code: 'ATT-2026-XYZ',
            questions_asked_count: 3,
            talks: [{ id: 'sub-own-1', topic_title: 'Lock Ordering with Co-Speakers', role: 'co_speaker' }],
            badges_earned: [{ slug: 'early-bird', name: 'Verified Attendee', icon_key: 'award' }],
            total_event_sessions: 2,
            total_event_attendees_checked_in: 65,
          },
        });
      }
      if (url === '/api/v1/events/ev-after-1/me/recap' && !recapExists) {
        return jsonResponse({ error: 'recap_not_found' }, 404);
      }
      return jsonResponse({}, 404);
    });

    const view = render(
      <MemoryRouter initialEntries={['/events/ev-after-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const afterSection = await screen.findByRole('region', { name: 'After this event' });
    expect(afterSection.querySelectorAll('[style]')).toHaveLength(0);
    expect(within(afterSection).getByRole('heading', { level: 3, name: 'Event materials' })).toBeInTheDocument();
    expect(within(afterSection).getByRole('heading', { level: 3, name: 'Your participation' })).toBeInTheDocument();
    // No section jump links, verification form or extra description under the title.
    expect(within(afterSection).queryByRole('navigation')).not.toBeInTheDocument();
    expect(within(afterSection).queryByLabelText(/certificate code/i)).not.toBeInTheDocument();
    expect(within(afterSection).queryByText(/Access post-event materials/i)).not.toBeInTheDocument();

    // Event materials: organizer recording and recap, per-talk slides, recording and repository.
    expect(within(afterSection).getByRole('link', { name: /Watch recording of the full event/i })).toHaveAttribute(
      'href',
      'https://video.example.test/event-keynote',
    );
    const readRecap = within(afterSection).getByRole('button', { name: 'Read recap' });
    expect(readRecap).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(readRecap);
    expect(await within(afterSection).findByText('Thank you all for joining us.')).toBeInTheDocument();
    expect(within(afterSection).getByRole('button', { name: 'Hide recap' })).toHaveAttribute('aria-expanded', 'true');

    expect(await within(afterSection).findByText(/lock-ordering-slides\.pdf/)).toBeInTheDocument();
    expect(
      within(afterSection).getByRole('link', { name: /Watch recording of Deploying Loco on AWS/i }),
    ).toHaveAttribute('href', 'https://video.example.test/talk-2');
    expect(
      within(afterSection).getByRole('link', { name: /View repository for Lock Ordering with Co-Speakers/i }),
    ).toHaveAttribute('href', 'https://github.com/example/lock-ordering');
    fireEvent.click(
      within(afterSection).getByRole('button', { name: /Download slides for Lock Ordering with Co-Speakers/i }),
    );
    await waitFor(() =>
      expect(windowOpenSpy).toHaveBeenCalledWith(
        'https://minio.example.test/slides.pdf?X-Amz-Signature=ok',
        '_blank',
        'noopener,noreferrer',
      ),
    );
    expect(within(afterSection).queryByText(/will appear here once published/i)).not.toBeInTheDocument();

    // Feedback already submitted and still editable.
    const feedbackRow = afterSection.querySelector('#feedback') as HTMLElement;
    expect(within(feedbackRow).getByRole('heading', { level: 4, name: 'Event feedback' })).toBeInTheDocument();
    expect(await within(feedbackRow).findByText('Submitted')).toBeInTheDocument();
    expect(within(feedbackRow).getByRole('link', { name: 'Edit feedback' })).toHaveAttribute(
      'href',
      '/events/ev-after-1?tab=feedback',
    );

    // The co-speaker sees the anonymous feedback on their talk in its own row.
    const talkRow = afterSection.querySelector('#talk-feedback') as HTMLElement;
    expect(within(talkRow).getByRole('link', { name: 'View talk feedback' })).toHaveAttribute(
      'href',
      '/me/submissions/sub-own-1',
    );

    // Both certificates: attendance (checked in) and speaker (approved co-speaker).
    const certRow = afterSection.querySelector('#certificate') as HTMLElement;
    expect(within(certRow).getByRole('link', { name: 'Download attendance certificate' })).toHaveAttribute(
      'href',
      '/me/participations/part-att-1/certificate',
    );
    expect(within(certRow).getByRole('link', { name: 'Download speaker certificate' })).toHaveAttribute(
      'href',
      '/me/participations/part-cospk-1/certificate',
    );

    // Personal recap: not created yet -> create -> details open.
    const recapRow = afterSection.querySelector('#personal-recap') as HTMLElement;
    expect(await within(recapRow).findByText('Personal recap is not yet available')).toBeInTheDocument();
    fireEvent.click(within(recapRow).getByRole('button', { name: 'Create recap' }));
    expect(await within(recapRow).findByText('Checked-in attendee & Co-speaker')).toBeInTheDocument();
    expect(within(recapRow).getByText(/3 questions asked/i)).toBeInTheDocument();
    expect(within(recapRow).getByText('Lock Ordering with Co-Speakers')).toBeInTheDocument();
    expect(within(recapRow).getByText('Verified Attendee')).toBeInTheDocument();
    expect(within(recapRow).getByRole('button', { name: 'Share recap card' })).toBeInTheDocument();
    expect(within(recapRow).getByRole('button', { name: 'Hide recap' })).toHaveAttribute('aria-expanded', 'true');
    view.unmount();

    // "Edit feedback" opens the feedback view, which links back to the event.
    render(
      <MemoryRouter initialEntries={['/events/ev-after-1?tab=feedback']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('heading', { name: /Event & session feedback/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to event' })).toHaveAttribute('href', '/events/ev-after-1');
    expect(
      await screen.findByText(/You are the speaker for this session, so you cannot rate it/i),
    ).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'After this event' })).not.toBeInTheDocument();
  });

  it('handles a closed feedback window, a missing check-in and load errors', async () => {
    const retryFn = vi.fn();
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser({ id: 'user-no-show' }));
      if (url === '/api/v1/events/ev-empty/my-feedback') {
        return jsonResponse({
          event_id: 'ev-empty',
          can_submit: false,
          unavailable_reason: 'window_closed',
          opens_at: relativeIso(-35),
          closes_at: relativeIso(-5),
          event_feedback: null,
          session_feedbacks: {},
        });
      }
      if (url === '/api/v1/events/ev-empty/me/recap') {
        return jsonResponse({ error: 'internal_error', description: 'Recap service unavailable' }, 500);
      }
      return jsonResponse({}, 404);
    });

    renderSection(
      buildCompletedEvent({
        id: 'ev-empty',
        ends_at: relativeIso(-35),
        has_recap: false,
        has_recording: false,
        recap_markdown: null,
        recording_url: null,
        viewer: {
          ...visitorViewer,
          participation: attendeePart({ participation_id: 'part-noshow', checked_in: false }),
          attendee_participation: attendeePart({ participation_id: 'part-noshow', checked_in: false }),
        },
      }),
      { programError: 'Failed to load talk materials.', onRetryProgram: retryFn },
    );

    expect(await screen.findByText('Could not load session materials')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(retryFn).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/will appear here once published/i)).not.toBeInTheDocument();

    const feedbackRow = document.getElementById('feedback') as HTMLElement;
    expect(await within(feedbackRow).findByText('Feedback closed')).toBeInTheDocument();
    expect(within(feedbackRow).queryByRole('link')).not.toBeInTheDocument();

    const certRow = document.getElementById('certificate') as HTMLElement;
    expect(within(certRow).getByText(/Only attendees who checked in at the event receive a certificate/i)).toBeInTheDocument();
    expect(within(certRow).queryByRole('link')).not.toBeInTheDocument();

    const recapRow = document.getElementById('personal-recap') as HTMLElement;
    expect(await within(recapRow).findByText('Could not load your personal recap.')).toBeInTheDocument();
    expect(within(recapRow).getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });

  it('switches the feedback action between submit, edit and view', async () => {
    let feedback: Record<string, unknown> = {
      event_id: 'ev-fb',
      can_submit: true,
      unavailable_reason: null,
      opens_at: relativeIso(-1),
      closes_at: '2027-01-11T05:00:00Z',
      event_feedback: null,
      session_feedbacks: {},
    };
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser());
      if (url === '/api/v1/events/ev-fb/my-feedback') return jsonResponse(feedback);
      return jsonResponse({}, 404);
    });
    const event = buildCompletedEvent({
      id: 'ev-fb',
      viewer: { ...visitorViewer, participation: attendeePart(), attendee_participation: attendeePart() },
    });

    const openView = renderSection(event, { nowMs: Date.parse('2026-12-20T00:00:00Z') });
    const submit = await screen.findByRole('link', { name: 'Submit feedback' });
    expect(submit).toHaveAttribute('href', '/events/ev-fb?tab=feedback');
    expect(screen.getByText('Open until Jan 11, 2027, 12:00 PM')).toBeInTheDocument();
    openView.unmount();

    feedback = {
      ...feedback,
      can_submit: false,
      unavailable_reason: 'window_closed',
      event_feedback: { id: 'efb-1', overall_rating: 4, comment: null, created_at: relativeIso(-3), updated_at: relativeIso(-3) },
    };
    renderSection(event);
    expect(await screen.findByText('Feedback closed')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'View feedback' })).toHaveAttribute('href', '/events/ev-fb?tab=feedback');
    expect(screen.queryByRole('link', { name: 'Submit feedback' })).not.toBeInTheDocument();
  });

  it('gives an approved speaker talk feedback and a speaker certificate without the attendee feedback row', async () => {
    const participantCalls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser({ id: 'user-speaker' }));
      if (url.includes('/my-feedback')) participantCalls.push(url);
      if (url === '/api/v1/events/ev-spk/me/recap') return jsonResponse({ error: 'recap_not_found' }, 404);
      return jsonResponse({}, 404);
    });

    renderSection(
      buildCompletedEvent({
        id: 'ev-spk',
        viewer: {
          ...visitorViewer,
          speaker_participation: {
            ...attendeePart(),
            type: 'speaker',
            status: 'approved',
            effective_status: 'approved',
            participation_id: 'part-spk-1',
            checked_in: false,
            registration_id: null,
            submission_id: 'sub-spk-1',
            reconfirmation_status: null,
          },
        },
      }),
      { canAccessFeedback: false },
    );

    expect(await screen.findByRole('heading', { level: 3, name: 'Your participation' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Event feedback' })).not.toBeInTheDocument();
    const talkRow = document.getElementById('feedback') as HTMLElement;
    expect(within(talkRow).getByRole('link', { name: 'View talk feedback' })).toHaveAttribute('href', '/me/submissions/sub-spk-1');
    expect(screen.getByRole('link', { name: 'Download certificate' })).toHaveAttribute(
      'href',
      '/me/participations/part-spk-1/certificate',
    );
    expect(await screen.findByRole('button', { name: 'Create recap' })).toBeInTheDocument();
    expect(participantCalls).toHaveLength(0);
  });

  it('shows guests the materials only, without participant requests', async () => {
    clearCsrfToken();
    const participantCalls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse({}, 401);
      if (url.includes('/my-feedback') || url.includes('/me/recap') || url.includes('/certificate')) {
        participantCalls.push(url);
      }
      return jsonResponse({}, 404);
    });

    const guestProgram: PublicProgramItemView[] = PROGRAM_ITEMS.map((item) => ({
      ...item,
      shared_slide: item.shared_slide ? { ...item.shared_slide, can_download: false } : null,
    }));

    renderSection(buildCompletedEvent({ id: 'ev-guest-1', viewer: null }), {
      program: { data: guestProgram, meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 } },
      canAccessFeedback: false,
    });

    expect(await screen.findByRole('link', { name: 'Sign in to download slides' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Your participation' })).not.toBeInTheDocument();
    expect(screen.queryByText(/Sign in for feedback/i)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/certificate code/i)).not.toBeInTheDocument();
    expect(document.querySelector('#materials')).not.toBeNull();
    expect(document.querySelector('#feedback')).toBeNull();
    expect(document.querySelector('#certificate')).toBeNull();
    expect(document.querySelector('#personal-recap')).toBeNull();
    expect(participantCalls).toHaveLength(0);
  });

  it('shows signed-in members who did not take part only the empty materials message', async () => {
    const participantCalls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser({ id: 'user-visitor' }));
      if (url.includes('/me/recap') || url.includes('/my-feedback') || url.includes('/certificate')) {
        participantCalls.push(url);
      }
      return jsonResponse({}, 404);
    });

    renderSection(
      buildCompletedEvent({ id: 'ev-visitor', recap_markdown: null, recording_url: null, viewer: visitorViewer }),
      { canAccessFeedback: false },
    );

    expect(
      await screen.findByText('Slides, recordings, photos and event recap will appear here once published.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Browse resource library' })).toHaveAttribute(
      'href',
      '/resources?event_id=ev-visitor',
    );
    expect(screen.queryByRole('heading', { name: 'Your participation' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Browse upcoming events/i })).not.toBeInTheDocument();
    expect(participantCalls).toHaveLength(0);
  });

  it('hides the participation rows from a restricted viewer', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser());
      return jsonResponse({}, 404);
    });

    renderSection(
      buildCompletedEvent({
        id: 'ev-restricted',
        viewer: {
          ...visitorViewer,
          participation: attendeePart(),
          attendee_participation: attendeePart(),
          self_service_restricted: true,
        },
      }),
    );

    expect(await screen.findByRole('heading', { level: 3, name: 'Event materials' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Your participation' })).not.toBeInTheDocument();
  });

  it('renders loading states and the not-yet-available states before the event completes', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser());
      if (url.endsWith('/me/recap')) return new Promise<Response>(() => undefined);
      return jsonResponse({}, 404);
    });

    const notYetView = renderSection(buildCompletedEvent({ status: 'published' }), {
      program: null,
      programLoading: true,
      canAccessFeedback: false,
    });
    expect(await screen.findByText('Loading event materials…')).toBeInTheDocument();
    expect(await screen.findByText('Certificate not yet available')).toBeInTheDocument();
    expect(screen.getByText('Personal recap is not yet available')).toBeInTheDocument();
    expect(screen.getByText('Feedback opens when the event ends.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /certificate/i })).not.toBeInTheDocument();
    notYetView.unmount();

    // Completed event while the personal recap request is still pending.
    renderSection(buildCompletedEvent(), { canAccessFeedback: false });
    expect(await screen.findByText('Checking your recap…')).toBeInTheDocument();
  });

  it('displays post_event_followup in EmailNotificationSettings and UnsubscribePage cleanly', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser());
      if (url === '/api/v1/me/notification-preferences') {
        if (init?.method === 'PUT') {
          return jsonResponse({
            data: [
              {
                type: 'event_published',
                email_enabled: false,
                consented_at: null,
              },
              {
                type: 'post_event_followup',
                email_enabled: false,
                consented_at: null,
              },
            ],
          });
        }
        return jsonResponse({
          data: [
            {
              type: 'event_published',
              email_enabled: false,
              consented_at: null,
            },
            {
              type: 'post_event_followup',
              email_enabled: true,
              consented_at: null,
            },
            {
              type: 'topic_request_status_changed',
              email_enabled: true,
              consented_at: null,
            },
          ],
        });
      }
      if (url.startsWith('/api/v1/notification-preferences/unsubscribe')) {
        return jsonResponse({ unsubscribed: true, type: 'post_event_followup' });
      }
      return jsonResponse({ data: [] });
    });

    const settingsView = render(
      <MemoryRouter>
        <AuthProvider>
          <EmailNotificationSettings />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Post-event follow-up emails')).toBeInTheDocument();
    expect(screen.getByText('Topic bank status updates')).toBeInTheDocument();
    settingsView.unmount();

    render(
      <MemoryRouter initialEntries={['/unsubscribe?token=tok-followup']}>
        <Routes>
          <Route path="/unsubscribe" element={<UnsubscribePage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/post-event follow-up/i)).toBeInTheDocument();
  });
});
