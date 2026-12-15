import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { EmailNotificationSettings } from '../account/EmailNotificationSettings';
import { UnsubscribePage } from '../../pages/public/UnsubscribePage';
import { AfterThisEventSection } from '../events/AfterThisEventSection';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventView, PublicProgramItemView, UserView } from '../../types/api';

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

  it('renders consolidated After this event hub for dual attendee + co-speaker with slides download, self-rating guard, dual certificates, and Personal Recap generate/view lifecycle', async () => {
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
      if (url.startsWith('/api/v1/events/ev-after-1/agenda')) {
        return jsonResponse({ data: [] });
      }
      if (url.startsWith('/api/v1/events/ev-after-1/announcements')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      }
      if (url === '/api/v1/events/ev-after-1/venue-map') return jsonResponse({}, 404);
      if (url === '/api/v1/events/ev-after-1/reactions') {
        return jsonResponse({
          event_id: 'ev-after-1',
          total_count: 0,
          counts: {},
          viewer_reaction: null,
        });
      }
      if (url.startsWith('/api/v1/events/ev-after-1/questions')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 50, total_items: 0, total_pages: 1 },
        });
      }
      if (url === '/api/v1/events/ev-after-1/presence') {
        return jsonResponse({ event_id: 'ev-after-1', active_count: 1, typing_count: 0 });
      }
      if (url === '/api/v1/events/ev-after-1/presence/heartbeat') {
        return jsonResponse({}, 200);
      }
      if (url === '/api/v1/me/ui-hints') {
        return jsonResponse({ dismissed_keys: [] });
      }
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
      if (url === '/api/v1/me/participations/part-att-1/certificate' && init?.method === 'POST') {
        return jsonResponse({
          id: 'cert-1',
          participation_id: 'part-att-1',
          certificate_code: 'ATT-2026-XYZ',
          role_kind: 'attendee',
          recipient_name: 'Minh Nguyen',
          event_id: 'ev-after-1',
          event_title: completedEvent.title,
          event_starts_at: completedEvent.starts_at,
          event_ends_at: completedEvent.ends_at,
          event_timezone: 'Asia/Ho_Chi_Minh',
          topic_title: null,
          issued_at: relativeIso(0),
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
      if (url === '/api/v1/events/ev-after-1/me/recap') {
        if (!recapExists) {
          return jsonResponse({ error: 'recap_not_found' }, 404);
        }
      }
      return jsonResponse({}, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/events/ev-after-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const afterSection = await screen.findByRole('region', { name: 'After this event' });
    expect(afterSection).toBeInTheDocument();
    // Zero inline style props in After this event section
    expect(afterSection.querySelectorAll('[style]')).toHaveLength(0);

    // Quick-jump navigation links
    const nav = within(afterSection).getByRole('navigation', { name: 'After this event sections' });
    expect(within(nav).getByRole('link', { name: 'Event Materials' })).toHaveAttribute('href', '#materials');
    expect(within(nav).getByRole('link', { name: 'Feedback' })).toHaveAttribute('href', '#feedback');
    expect(within(nav).getByRole('link', { name: 'Certificate' })).toHaveAttribute('href', '#certificate');
    expect(within(nav).getByRole('link', { name: 'Personal Recap' })).toHaveAttribute('href', '#personal-recap');

    // No duplicated Knowledge Hub or Feedback panel outside After this event
    expect(container.querySelectorAll('[data-slot="event-knowledge-hub"]')).toHaveLength(1);
    expect(container.querySelectorAll('#feedback')).toHaveLength(1);

    // Event Materials & presigned slide download
    expect(await within(afterSection).findByText('lock-ordering-slides.pdf')).toBeInTheDocument();
    fireEvent.click(within(afterSection).getByRole('button', { name: /Download slides/i }));
    await waitFor(() =>
      expect(windowOpenSpy).toHaveBeenCalledWith(
        'https://minio.example.test/slides.pdf?X-Amz-Signature=ok',
        '_blank',
        'noopener,noreferrer',
      ),
    );

    // Feedback status & co-speaker self-rating guard
    expect(await within(afterSection).findByText('Submitted')).toBeInTheDocument();
    expect(within(afterSection).getByText('Not submitted')).toBeInTheDocument();
    expect(
      within(afterSection).getByText(/You are the speaker for this session, so you cannot rate it/i),
    ).toBeInTheDocument();
    // Public scores must never be rendered on public event page
    expect(within(afterSection).queryByText(/\/ 5$/)).not.toBeInTheDocument();

    // Dual Certificates (Attendance + Speaker)
    const certSection = afterSection.querySelector('#certificate') as HTMLElement;
    expect(within(certSection).getByText('Attendance Certificate')).toBeInTheDocument();
    expect(within(certSection).getByText('Speaker Certificate')).toBeInTheDocument();
    const issueButtons = within(certSection).getAllByRole('button', { name: /Get verification code/i });
    expect(issueButtons).toHaveLength(2);
    fireEvent.click(issueButtons[0]);
    expect(await within(certSection).findByText('ATT-2026-XYZ')).toBeInTheDocument();

    // Personal Recap: initial 404 unavailable -> generate -> full summary
    const recapSection = afterSection.querySelector('#personal-recap') as HTMLElement;
    expect(await within(recapSection).findByText('Personal Recap unavailable')).toBeInTheDocument();
    fireEvent.click(within(recapSection).getByRole('button', { name: /Generate personal recap/i }));
    expect(await within(recapSection).findByText('Checked-in attendee & Co-speaker')).toBeInTheDocument();
    expect(within(recapSection).getByText(/3 questions asked/i)).toBeInTheDocument();
    expect(within(recapSection).getByText('Lock Ordering with Co-Speakers')).toBeInTheDocument();
    expect(within(recapSection).getByText('Verified Attendee')).toBeInTheDocument();
  });

  it('handles Materials unavailable, Certificate ineligible, Feedback expired, and Error/Loading states cleanly', async () => {
    const retryFn = vi.fn();
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResponse(buildUser({ id: 'user-no-show' }));
      }
      if (url === '/api/v1/events/ev-empty/me/recap') {
        return jsonResponse({ error: 'internal_error', description: 'Recap service unavailable' }, 500);
      }
      return jsonResponse({}, 404);
    });

    const ineligibleEvent = buildCompletedEvent({
      id: 'ev-empty',
      ends_at: relativeIso(-35),
      has_recap: false,
      has_recording: false,
      recap_markdown: null,
      recording_url: null,
      viewer: {
        participation: {
          type: 'attendee',
          status: 'registered',
          effective_status: 'registered',
          participation_id: 'part-noshow',
          checked_in: false,
          registration_id: 'reg-noshow',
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
          participation_id: 'part-noshow',
          checked_in: false,
          registration_id: 'reg-noshow',
          submission_id: null,
          reconfirmation_status: 'not_requested',
          reconfirmation_requested_at: null,
          reconfirmation_responded_at: null,
          reconfirmation_open_at: null,
          reconfirmation_auto_release_deadline_at: null,
          can_reconfirm: false,
        },
        speaker_participation: null,
        co_speaker_participation: null,
        self_service_restricted: false,
        restriction: null,
        can_manage: false,
        staff_role: null,
      },
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <AfterThisEventSection
            event={ineligibleEvent}
            program={{ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }}
            programLoading={false}
            programError="Failed to load talk materials."
            onRetryProgram={retryFn}
            canAccessFeedback={false}
            nowMs={Date.now()}
            eventPath="/events/ev-empty"
          />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Materials unavailable')).toBeInTheDocument();
    expect(screen.getByText('Could not load session materials')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(retryFn).toHaveBeenCalledTimes(1);

    expect(await screen.findByText('Feedback window closed')).toBeInTheDocument();
    expect(await screen.findByText('Certificate ineligible')).toBeInTheDocument();
    expect(
      screen.getByText(/Attendance certificates require a recorded check-in/i),
    ).toBeInTheDocument();
    expect(await screen.findByText('Could not load Personal Recap')).toBeInTheDocument();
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

  it('renders Unauthorized guest state cleanly without unsolicited API calls and supports certificate verification lookup', async () => {
    clearCsrfToken();
    const unauthorizedCalls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse({}, 401);
      if (url.includes('/my-feedback') || url.includes('/me/recap') || url.includes('/certificate')) {
        unauthorizedCalls.push(url);
      }
      return jsonResponse({}, 404);
    });

    const guestProgram: PublicProgramItemView[] = PROGRAM_ITEMS.map((item) => ({
      ...item,
      shared_slide: item.shared_slide
        ? { ...item.shared_slide, can_download: false }
        : null,
    }));

    render(
      <MemoryRouter initialEntries={['/events/ev-guest-1']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/events/:eventId"
              element={
                <AfterThisEventSection
                  event={buildCompletedEvent({ id: 'ev-guest-1', viewer: null })}
                  program={{
                    data: guestProgram,
                    meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 },
                  }}
                  programLoading={false}
                  programError={null}
                  onRetryProgram={() => undefined}
                  canAccessFeedback={false}
                  nowMs={Date.now()}
                  eventPath="/events/ev-guest-1"
                />
              }
            />
            <Route path="/certificates/:code" element={<div>Certificate verified route</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('link', { name: 'Sign in to download slides' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sign in for feedback, certificate & recap' })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'After this event sections' })).toBeInTheDocument();
    expect(document.querySelector('#materials')).not.toBeNull();
    expect(document.querySelector('#feedback')).not.toBeNull();
    expect(document.querySelector('#certificate')).not.toBeNull();
    expect(document.querySelector('#personal-recap')).not.toBeNull();
    expect(unauthorizedCalls).toHaveLength(0);

    // Certificate code lookup validation + navigation
    fireEvent.click(screen.getByRole('button', { name: /Verify code/i }));
    expect(await screen.findByText('Enter a certificate code to verify.')).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('Verify a certificate code'), {
      target: { value: 'CERT-OK-42' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Verify code/i }));
    expect(await screen.findByText('Certificate verified route')).toBeInTheDocument();
  });

  it('renders Loading states and Certificate not yet available state cleanly', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return jsonResponse(buildUser());
      if (url.endsWith('/me/recap')) return new Promise<Response>(() => undefined);
      return jsonResponse({}, 404);
    });

    const inProgressEvent = buildCompletedEvent({ status: 'published' });

    const notYetView = render(
      <MemoryRouter>
        <AuthProvider>
          <AfterThisEventSection
            event={inProgressEvent}
            program={null}
            programLoading
            programError={null}
            onRetryProgram={() => undefined}
            canAccessFeedback={false}
            nowMs={Date.now()}
            eventPath="/events/ev-after-1"
          />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Loading event materials…')).toBeInTheDocument();
    expect(await screen.findAllByText('Certificate not yet available')).toHaveLength(2);
    notYetView.unmount();

    // Completed event with pending Personal Recap fetch displays Personal Recap LoadingState.
    render(
      <MemoryRouter>
        <AuthProvider>
          <AfterThisEventSection
            event={buildCompletedEvent()}
            program={null}
            programLoading={false}
            programError={null}
            onRetryProgram={() => undefined}
            canAccessFeedback={false}
            nowMs={Date.now()}
            eventPath="/events/ev-after-1"
          />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Loading personal recap…')).toBeInTheDocument();
  });
});
