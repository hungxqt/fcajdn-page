import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import * as shareCardsLib from '../../lib/shareCards';
import { MyCertificatePage } from '../../pages/me/MyCertificatePage';
import { MyEngagementPage } from '../../pages/me/MyEngagementPage';
import { registerWave5WebComponents } from '../../web-components';
import type { CertificateOwnerView, EventView, MyEventRecapSummaryView, UserView } from '../../types/api';
import { AfterThisEventSection } from '../events/AfterThisEventSection';

function jsonResp(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function buildUser(): UserView {
  return {
    id: 'user-share-1',
    email: 'member@example.test',
    name: 'Nguyễn Trần Hoàng Anh',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-09-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-09-02T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-09-02T00:00:00Z' },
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
      job_title: 'Cloud Architect',
      company_name: 'FCAJ',
      linkedin_url: null,
      facebook_url: null,
      complete: true,
      missing_fields: [],
    },
  };
}

const SAMPLE_CERT: CertificateOwnerView = {
  id: 'cert-row-1',
  participation_id: 'part-spk-1',
  certificate_code: 'FCAJ-SPK7-8899-0011-2233',
  role_kind: 'speaker',
  recipient_name: 'Nguyễn Trần Hoàng Anh',
  event_id: 'ev-completed-1',
  event_title: 'FCAJ Da Nang AI & Cloud Day 2026',
  event_starts_at: '2026-10-10T01:30:00Z',
  event_ends_at: '2026-10-10T05:00:00Z',
  event_timezone: 'Asia/Ho_Chi_Minh',
  topic_title: 'Designing Deterministic Async Workers',
  issued_at: '2026-10-10T06:00:00Z',
};

const SAMPLE_RECAP: MyEventRecapSummaryView = {
  id: 'recap-1',
  event_id: 'ev-completed-1',
  event_title: 'FCAJ Da Nang AI & Cloud Day 2026',
  event_starts_at: '2026-10-10T01:30:00Z',
  event_ends_at: '2026-10-10T05:00:00Z',
  event_timezone: 'Asia/Ho_Chi_Minh',
  generated_at: '2026-10-10T07:00:00Z',
  summary: {
    role_summary: 'Speaker & Attendee',
    checked_in: true,
    checked_in_at: '2026-10-10T01:35:00Z',
    feedback_submitted: true,
    certificate_code: SAMPLE_CERT.certificate_code,
    questions_asked_count: 5,
    talks: [
      {
        id: 'sub-1',
        topic_title: 'Designing Deterministic Async Workers',
        role: 'speaker',
      },
    ],
    badges_earned: [{ slug: 'first-talk', name: 'First Talk', icon_key: 'mic' }],
    total_event_sessions: 3,
    total_event_attendees_checked_in: 72,
  },
};

describe('Share cards UI integrations across Certificate, After-This-Event, and Engagement Hub', () => {
  const origCreateUrl = URL.createObjectURL;
  const origRevokeUrl = URL.revokeObjectURL;

  beforeEach(() => {
    registerWave5WebComponents();
    setCsrfToken('csrf-share-int');
    URL.createObjectURL = vi.fn(() => 'blob:mock-preview-url');
    URL.revokeObjectURL = vi.fn();
    vi.spyOn(shareCardsLib, 'renderShareCardToBlob').mockResolvedValue(
      new Blob(['png'], { type: 'image/png' }),
    );
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
    URL.createObjectURL = origCreateUrl;
    URL.revokeObjectURL = origRevokeUrl;
  });

  it('MyCertificatePage opens ShareCardDialog with speaker certificate details', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.endsWith('/api/v1/me')) {
        return jsonResp(buildUser());
      }
      if (url.endsWith('/api/v1/auth/bootstrap')) {
        return jsonResp({
          authenticated: true,
          mfa_pending: false,
          user: buildUser(),
          csrf_token: 'csrf-share-int',
        });
      }
      if (url.endsWith('/api/v1/me/participations/part-spk-1/certificate') && init?.method === 'POST') {
        return jsonResp(SAMPLE_CERT);
      }
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/me/participations/part-spk-1/certificate']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/me/participations/:participationId/certificate"
              element={<MyCertificatePage />}
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const shareBtn = await screen.findByRole('button', { name: /create share card/i });
    fireEvent.click(shareBtn);

    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: /share card studio/i })).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/show talk topic/i)).toBeInTheDocument();
    await waitFor(() => {
      expect(within(dialog).getByRole('img', { name: /share card preview/i })).toHaveAttribute(
        'src',
        'blob:mock-preview-url',
      );
    });
  });

  it('AfterThisEventSection triggers certificate mint-on-share and personal recap share card', async () => {
    let mintCalls = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.endsWith('/api/v1/me')) {
        return jsonResp(buildUser());
      }
      if (url.endsWith('/api/v1/auth/bootstrap')) {
        return jsonResp({
          authenticated: true,
          mfa_pending: false,
          user: buildUser(),
          csrf_token: 'csrf-share-int',
        });
      }
      if (url.endsWith('/api/v1/me/participations/part-spk-1/certificate') && init?.method === 'POST') {
        mintCalls += 1;
        return jsonResp(SAMPLE_CERT);
      }
      if (url.endsWith('/api/v1/events/ev-completed-1/me/recap')) {
        return jsonResp(SAMPLE_RECAP);
      }
      if (url.endsWith('/api/v1/events/ev-completed-1/feedback/me')) {
        return jsonResp({ error: 'not_found' }, 404);
      }
      return jsonResp({}, 404);
    });

    const speakerPart = {
      type: 'speaker' as const,
      status: 'approved' as const,
      effective_status: 'approved',
      participation_id: 'part-spk-1',
      checked_in: false,
      registration_id: null,
      submission_id: 'sub-1',
      reconfirmation_status: null,
      reconfirmation_requested_at: null,
      reconfirmation_responded_at: null,
      reconfirmation_open_at: null,
      reconfirmation_auto_release_deadline_at: null,
      can_reconfirm: false,
    };

    const completedEvent: EventView = {
      id: 'ev-completed-1',
      title: 'FCAJ Da Nang AI & Cloud Day 2026',
      description: 'Completed summit event.',
      selection_criteria_note: null,
      status: 'completed',
      starts_at: '2026-10-10T01:30:00Z',
      ends_at: '2026-10-10T05:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
      location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
      capacity: 100,
      registered_count: 72,
      seats_remaining: 28,
      registration_opens_at: null,
      registration_closes_at: null,
      registration_window: { opens_at: null, closes_at: null, is_open: false },
      speaker_application_window: {
        enabled: true,
        closes_at: null,
        is_open: false,
      },
      speaker_materials_closes_at: null,
      max_speakers: 5,
      approved_speaker_count: 3,
      banner_version: '0',
      banner: null,
      published_at: '2026-10-01T00:00:00Z',
      cancelled_at: null,
      cancellation_reason: null,
      has_recap: true,
      has_recording: false,
      recap_markdown: 'Great event!',
      recording_url: null,
      series: null,
      topic_tags: ['cloud'],
      qa_enabled: true,
      qa_require_check_in: true,
      networking_directory_enabled: true,
      intake_questions: [],
      created_at: '2026-10-01T00:00:00Z',
      updated_at: '2026-10-10T06:00:00Z',
      viewer: {
        participation: speakerPart,
        attendee_participation: null,
        speaker_participation: speakerPart,
        co_speaker_participation: null,
        self_service_restricted: false,
        restriction: null,
        can_manage: false,
        staff_role: null,
      },
    };

    render(
      <MemoryRouter>
        <AuthProvider>
          <AfterThisEventSection
            event={completedEvent}
            program={{ data: [], meta: { page: 1, page_size: 25, total_pages: 0, total_items: 0 } }}
            programLoading={false}
            programError={null}
            onRetryProgram={vi.fn()}
            canAccessFeedback={false}
            nowMs={Date.parse('2026-10-11T00:00:00Z')}
            eventPath="/events/ev-completed-1"
          />
        </AuthProvider>
      </MemoryRouter>,
    );

    const shareCertBtn = await screen.findByRole('button', { name: /^share card$/i });
    fireEvent.click(shareCertBtn);

    await waitFor(() => expect(mintCalls).toBe(1));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByRole('img', { name: /speaker certificate/i })).toBeInTheDocument();
    });

    fireEvent.click(within(dialog).getByRole('button', { name: /close dialog/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const shareRecapBtn = await screen.findByRole('button', { name: /share recap card/i });
    fireEvent.click(shareRecapBtn);
    const recapDialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(recapDialog).getByRole('img', { name: /event recap/i })).toBeInTheDocument();
    });
  });

  it('MyEngagementPage lists certificates, recaps, milestones, and earned badges with Share card actions', async () => {
    const requestedCertQueries: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url.endsWith('/api/v1/me')) {
        return jsonResp(buildUser());
      }
      if (url.endsWith('/api/v1/auth/bootstrap')) {
        return jsonResp({
          authenticated: true,
          mfa_pending: false,
          user: buildUser(),
          csrf_token: 'csrf-share-int',
        });
      }
      if (url.includes('/api/v1/me/co-speaker-invitations')) {
        return jsonResp({ data: [], meta: { page: 1, page_size: 25, total_pages: 0, total_items: 0 } });
      }
      if (url.endsWith('/api/v1/me/badges')) {
        return jsonResp({
          earned_count: 1,
          total_count: 2,
          data: [
            {
              id: 'b-1',
              slug: 'first-check-in',
              name: 'First Check-In',
              description: 'Checked in to your first FCAJ Da Nang event.',
              icon_key: 'award',
              earned: true,
              awarded_at: '2026-10-10T03:00:00Z',
            },
            {
              id: 'b-2',
              slug: 'first-talk',
              name: 'First Talk',
              description: 'Presented at an event.',
              icon_key: 'mic',
              earned: false,
              awarded_at: null,
            },
          ],
        });
      }
      if (url.endsWith('/api/v1/me/calendar-feed')) {
        return jsonResp({
          has_token: false,
          rotated_at: null,
          feed_url: null,
          public_feed_url: '/api/v1/events/calendar.ics',
        });
      }
      if (url.includes('/api/v1/me/certificates')) {
        requestedCertQueries.push(url);
        return jsonResp({
          data: [SAMPLE_CERT],
          meta: { page: 1, page_size: 10, total_pages: 1, total_items: 1 },
        });
      }
      if (url.includes('/api/v1/me/recaps')) {
        return jsonResp({
          data: [SAMPLE_RECAP],
          meta: { page: 1, page_size: 10, total_pages: 1, total_items: 1 },
        });
      }
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/me/engagement']}>
        <AuthProvider>
          <MyEngagementPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    const certsPanel = await screen.findByText('Earned certificates');
    expect(certsPanel).toBeInTheDocument();
    expect(await screen.findByText(SAMPLE_CERT.certificate_code)).toBeInTheDocument();
    expect(await screen.findByText('Event recaps')).toBeInTheDocument();
    expect(await screen.findByText('Community milestones')).toBeInTheDocument();

    // Filter certificates by Speaker role.
    const speakerFilterBtn = screen.getByRole('button', { name: 'Speaker' });
    fireEvent.click(speakerFilterBtn);
    await waitFor(() => {
      expect(requestedCertQueries.some((u) => u.includes('role_kind=speaker'))).toBe(true);
    });

    // Open Share card dialog from milestone panel.
    const milestoneCard = screen.getByText('Community milestones').closest('[data-slot="my-milestones-panel"]')!;
    const shareMilestoneBtn = within(milestoneCard as HTMLElement).getAllByRole('button', {
      name: /share card/i,
    })[0];
    fireEvent.click(shareMilestoneBtn);

    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByRole('img', { name: /community milestone/i })).toBeInTheDocument();
    });
  });
});
