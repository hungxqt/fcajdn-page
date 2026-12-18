import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { registerWave5WebComponents } from '../../web-components';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { EventVenueMapSection } from '../events/EventVenueMapSection';
import { EventLiveInteractionSection } from '../events/EventLiveInteractionSection';
import { TopicBankPage } from '../../pages/public/TopicBankPage';
import { AdminAnalyticsPage } from '../../pages/admin/AdminAnalyticsPage';
import type {
  AdminAnalyticsOverviewView,
  EventPresenceSummaryView,
  EventQuestionView,
  EventReactionsSummaryView,
  EventVenueMapView,
  TopicRequestView,
  UserView,
} from '../../types/api';

function jsonResp(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeMemberUser(role: 'user' | 'admin' = 'user'): UserView {
  return {
    id: 'user-1',
    email: 'member@example.com',
    name: 'Minh Member',
    role,
    status: 'active',
    email_verified: true,
    email_ownership: { status: 'proven', proven_at: '2026-10-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_otp' },
    created_at: '2026-09-01T00:00:00Z',
    avatar: null,
    default_speaker_bio: null,
    speaker_headline: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
    applicant_profile: null,
    mfa_enabled: false,
    has_speaker_profile: false,
  } as unknown as UserView;
}

describe('Wave 5 components & accessibility workflows', () => {
  beforeEach(() => {
    registerWave5WebComponents();
    setCsrfToken('csrf-wave5');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('ConfirmDialog renders native modal controls, safe cancel initial focus, and callbacks', async () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(
      <ConfirmDialog
        open
        destructive
        title="Revoke device session?"
        description="This immediately signs out that device."
        confirmLabel="Revoke session"
        cancelLabel="Keep session"
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );

    const cancelBtn = await screen.findByRole('button', { name: 'Keep session' });
    expect(screen.getByText('Revoke device session?')).toBeInTheDocument();
    expect(screen.getByText('This immediately signs out that device.')).toBeInTheDocument();
    await waitFor(() => expect(cancelBtn).toHaveFocus());

    fireEvent.click(screen.getByRole('button', { name: 'Revoke session' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);

    fireEvent.click(cancelBtn);
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('Web Components register custom elements with CSP-safe open shadow DOM and Space keyboard toggle', () => {
    const card = document.createElement('ui-card');
    card.setAttribute('variant', 'highlight');
    document.body.appendChild(card);
    expect(card.shadowRoot).not.toBeNull();
    expect(card.shadowRoot?.querySelector('style')).toBeNull();
    expect(card.shadowRoot?.querySelector('slot')).not.toBeNull();
    expect(card.dataset.variant).toBe('highlight');

    const toggle = document.createElement('ui-toggle') as HTMLElement & { checked: boolean };
    toggle.textContent = 'Opt in';
    document.body.appendChild(toggle);
    expect(toggle.shadowRoot?.querySelector('style')).toBeNull();
    expect(toggle.tabIndex).toBe(0);

    const events: boolean[] = [];
    toggle.addEventListener('ui-toggle-change', (e) => {
      events.push((e as CustomEvent<{ checked: boolean }>).detail.checked);
    });
    fireEvent.keyDown(toggle, { key: ' ' });
    expect(toggle.checked).toBe(true);
    expect(events).toEqual([true]);

    card.remove();
    toggle.remove();
  });

  it('EventVenueMapSection renders interactive SVG zones + accessible table and syncs zone selection', async () => {
    const venueMap: EventVenueMapView = {
      id: 'map-1',
      event_id: 'ev-1',
      title: 'Tech Hub Floor 2',
      width: 1000,
      height: 600,
      updated_at: '2026-11-20T00:00:00Z',
      zones: [
        {
          id: 'z-stage',
          label: 'Main Auditorium',
          kind: 'stage',
          x: 20,
          y: 20,
          width: 400,
          height: 200,
          capacity: 150,
          description: 'Keynotes and panels',
          color_token: 'brand',
        },
        {
          id: 'z-desk',
          label: 'Check-in Desk',
          kind: 'check_in',
          x: 500,
          y: 20,
          width: 240,
          height: 120,
          capacity: 20,
          description: 'Badge pickup',
          color_token: 'accent',
        },
      ],
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (String(input).includes('/api/v1/events/ev-1/venue-map')) {
        return jsonResp(venueMap);
      }
      return jsonResp({}, 404);
    });

    render(<EventVenueMapSection eventId="ev-1" />);

    expect(await screen.findByText('Venue layout: Tech Hub Floor 2')).toBeInTheDocument();
    expect(screen.getAllByText('Keynotes and panels').length).toBeGreaterThanOrEqual(1);

    const deskSvgButton = screen.getByRole('button', { name: 'Check-in Desk (Check-in desk)' });
    fireEvent.keyDown(deskSvgButton, { key: 'Enter' });
    expect((await screen.findAllByText('Badge pickup')).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('table')).toHaveClass('wave5-table-stacked');
  });

  it('EventLiveInteractionSection loads Q&A/reactions/presence and submits a question + upvote + reaction', async () => {
    const questions: EventQuestionView[] = [
      {
        id: 'q-1',
        event_id: 'ev-1',
        session: null,
        body: 'Will slides be shared right after the keynote?',
        is_anonymous: false,
        status: 'open',
        is_pinned: false,
        upvote_count: 3,
        viewer_has_upvoted: false,
        is_author: false,
        author: { id: 'u-2', name: 'Lan' },
        answered_at: null,
        created_at: '2026-11-20T03:00:00Z',
        updated_at: '2026-11-20T03:00:00Z',
      },
    ];
    let reactionsSummary: EventReactionsSummaryView = {
      window_seconds: 60,
      total_count: 1,
      counts: [{ reaction_kind: 'applause', count: 1 }],
      recent: [],
    };
    const presenceSummary: EventPresenceSummaryView = {
      ttl_seconds: 60,
      active_count: 8,
      typing_count: 1,
      event_surface_count: 5,
      qa_surface_count: 3,
      program_surface_count: 0,
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') return jsonResp(makeMemberUser());
      if (url === '/api/v1/me/ui-hints') return jsonResp({ dismissed_keys: [] });
      if (url.startsWith('/api/v1/events/ev-1/questions') && method === 'GET') {
        return jsonResp({ data: questions, meta: { total_items: questions.length } });
      }
      if (url === '/api/v1/events/ev-1/questions' && method === 'POST') {
        const created: EventQuestionView = {
          id: 'q-2',
          event_id: 'ev-1',
          session: null,
          body: 'How does PG 17 logical replication behave on failover?',
          is_anonymous: true,
          status: 'open',
          is_pinned: false,
          upvote_count: 0,
          viewer_has_upvoted: false,
          is_author: true,
          author: { id: 'user-1', name: 'Minh Member' },
          answered_at: null,
          created_at: '2026-11-20T03:05:00Z',
          updated_at: '2026-11-20T03:05:00Z',
        };
        return jsonResp(created, 201);
      }
      if (url === '/api/v1/events/ev-1/questions/q-1/upvote' && method === 'POST') {
        return jsonResp({ ...questions[0], upvote_count: 4, viewer_has_upvoted: true });
      }
      if (url.startsWith('/api/v1/events/ev-1/reactions') && method === 'GET') {
        return jsonResp(reactionsSummary);
      }
      if (url === '/api/v1/events/ev-1/reactions' && method === 'POST') {
        reactionsSummary = {
          ...reactionsSummary,
          total_count: 2,
          counts: [{ reaction_kind: 'applause', count: 2 }],
        };
        return jsonResp(reactionsSummary, 201);
      }
      if (url.startsWith('/api/v1/events/ev-1/presence')) {
        return jsonResp(presenceSummary);
      }
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <AuthProvider>
          <EventLiveInteractionSection
            eventId="ev-1"
            availability={{ qa: 'live', polls: 'off', engagement: true }}
            qaRequireCheckIn={false}
            locationPathWithSearch="/events/ev-1"
          />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Will slides be shared right after the keynote?')).toBeInTheDocument();
    expect(screen.getByText(/8 people here now/)).toBeInTheDocument();

    fireEvent.click(await screen.findByRole('button', { name: 'Ask a question' }));
    const textbox = await screen.findByLabelText(/Ask the speakers or organizers/i);
    fireEvent.change(textbox, {
      target: { value: 'How does PG 17 logical replication behave on failover?' },
    });
    const form = textbox.closest('form');
    expect(form).not.toBeNull();
    fireEvent.submit(form!);
    await waitFor(() => {
      expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    });
    expect(
      screen.getByText('How does PG 17 logical replication behave on failover?'),
    ).toBeInTheDocument();

    const upvoteBtn = screen.getByRole('button', { name: 'Upvote question (3 votes)' });
    fireEvent.click(upvoteBtn);
    await waitFor(() => expect(upvoteBtn).toHaveAttribute('aria-pressed', 'true'));
    expect(upvoteBtn).toHaveTextContent('4');

    fireEvent.click(screen.getByRole('button', { name: 'Applause reaction (1)' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Applause reaction (2)' })).toBeInTheDocument(),
    );
  });

  it.each(['user', 'admin'] as const)('TopicBankPage supports voting and CFP links for %s', async (role) => {
    const topics: TopicRequestView[] = [
      {
        id: 'top-1',
        title: 'WebAssembly AudioWorklet Deep Dive',
        description: 'DSP pipelines without stalling UI threads.',
        tags: ['wasm', 'audio'],
        status: 'accepted_for_cfp',
        vote_count: 14,
        speaker_interest_count: 1,
        viewer_has_voted: false,
        viewer_has_speaker_interest: false,
        viewer_speaker_interest_note: null,
        can_withdraw: false,
        is_author: false,
        author: { id: 'u-3', name: 'Khoa' },
        target_event: { id: 'ev-next', title: 'Frontend Conf 2027' },
        moderation_note: null,
        merged_into_topic: null,
        merged_at: null,
        withdrawn_at: null,
        created_at: '2026-11-18T00:00:00Z',
        updated_at: '2026-11-18T00:00:00Z',
      },
    ];

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') return jsonResp(makeMemberUser(role));
      if (url === '/api/v1/me/ui-hints') return jsonResp({ dismissed_keys: [] });
      if (url.startsWith('/api/v1/topic-bank/top-1/vote') && method === 'POST') {
        return jsonResp({ id: 'top-1', vote_count: 15, viewer_has_voted: true });
      }
      if (url.startsWith('/api/v1/topic-bank')) {
        return jsonResp({ data: topics, meta: { page: 1, page_size: 50, total_items: 1, total_pages: 1 } });
      }
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/topic-bank']}>
        <AuthProvider>
          <Routes>
            <Route path="/topic-bank" element={<TopicBankPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('WebAssembly AudioWorklet Deep Dive')).toBeInTheDocument();
    const proposeLink = screen.getByRole('link', { name: 'Propose talk' });
    expect(proposeLink).toHaveAttribute(
      'href',
      '/events/ev-next/apply?topic_request_id=top-1&title=WebAssembly%20AudioWorklet%20Deep%20Dive',
    );

    const voteBtn = screen.getByRole('button', { pressed: false });
    fireEvent.click(voteBtn);
    await waitFor(() => expect(voteBtn).toHaveAttribute('aria-pressed', 'true'));
    expect(voteBtn).toHaveTextContent('15');
    expect(fetchMock.mock.calls.some(([url]) => String(url).includes('sort=top'))).toBe(true);
    expect(screen.queryByLabelText('Change status for WebAssembly AudioWorklet Deep Dive')).not.toBeInTheDocument();
    if (role === 'admin') {
      expect(screen.getByRole('link', { name: 'Moderate in admin' })).toHaveAttribute('href', '/admin/topic-bank');
    } else {
      expect(screen.queryByRole('link', { name: 'Moderate in admin' })).not.toBeInTheDocument();
    }
  });

  it('TopicBankPage requests the exact topic for a public context link', async () => {
    const id = 'f6c40b1b-62b0-4946-b648-e48a527483ae';
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/me') return jsonResp(makeMemberUser());
      if (url === '/api/v1/me/ui-hints') return jsonResp({ dismissed_keys: [] });
      if (url.startsWith('/api/v1/topic-bank')) return jsonResp({ data: [], meta: {} });
      return jsonResp({}, 404);
    });
    render(
      <MemoryRouter initialEntries={['/topic-bank?topic_id=' + id]}>
        <AuthProvider><TopicBankPage /></AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('link', { name: 'View all topics' })).toHaveAttribute('href', '/topic-bank');
    await waitFor(() => expect(fetchMock.mock.calls.some(([url]) => String(url).includes('topic_id=' + id))).toBe(true));
  });

  it('AdminAnalyticsPage pages series and expanded monthly cohorts independently', async () => {
    const overview: AdminAnalyticsOverviewView = {
      granularity: 'monthly',
      timezone: 'Asia/Ho_Chi_Minh',
      all_time: false,
      kpis: {
        total_events: 12,
        published_events: 10,
        completed_events: 9,
        draft_events: 0,
        cancelled_events: 0,
        total_registrations: 420,
        total_check_ins: 336,
        overall_check_in_rate_pct: 80,
        total_speaker_submissions: 30,
        approved_speaker_submissions: 18,
        repeat_attendee_count: 95,
        retention_rate_pct: 42.5,
        total_qa_questions: 64,
        avg_feedback_rating: 4.8,
        total_community_members: 200,
        total_accounts_all_statuses: 210,
        active_community_members: 185,
        unique_participants: 224,
        window_repeat_rate_pct: 42.5,
        lifetime_return_rate_pct: 55.0,
        events_per_month: 1.0,
        tracked_events_count: 9,
        tracked_conversion_rate_pct: 80.0,
        no_show_rate_pct: 20.0,
        knowledge_sharing_hours: 18.0,
        participant_learning_hours: 250.0,
        reconfirmation_confirmed_rate_pct: 90.0,
        seats_released_via_reconfirmation: 4,
      },
      cohorts: Array.from({ length: 11 }, (_, index) => {
        const period = '2026-' + String(11 - index).padStart(2, '0');
        return {
          month: period,
          period_key: period,
          events_count: 2,
          unique_attendees: 88,
          new_attendees: 52,
          returning_attendees: 36,
          registrations_count: 100,
          check_ins_count: 84,
          knowledge_sharing_hours: 1.5,
        };
      }),
      funnel: {
        attendee_applied: 500,
        attendee_approved: 420,
        attendee_checked_in: 336,
        speaker_applied: 30,
        speaker_approved: 18,
        feedback_submitted: 150,
      },
      series_breakdown: [
        {
          id: 'ser-1',
          slug: 'rust-da-nang',
          title: 'Rust Da Nang',
          events_count: 4,
          total_registered: 200,
          total_checked_in: 170,
          check_in_rate_pct: 85,
        },
        ...Array.from({ length: 49 }, (_, index) => ({
          id: 'series-' + (index + 2),
          slug: 'series-' + (index + 2),
          title: 'Series ' + (index + 2),
          events_count: 1,
          total_registered: 20,
          total_checked_in: 10,
          check_in_rate_pct: 50,
        })),
      ],
      topic_tags_breakdown: [
        { tag: 'rust', events_count: 4, total_registered: 200, total_checked_in: 170 },
      ],
      attribution_summary: {
        total_attributed_applicants: 0,
        by_channel: [],
        top_sources: [],
        top_campaigns: [],
      },
      speakers: {
        total_submissions: 30,
        approved_submissions: 18,
        rejected_submissions: 4,
        pending_submissions: 8,
        approval_rate_pct: 60,
        unique_approved_speakers: 14,
        first_time_speakers: 8,
        repeat_speakers: 6,
        co_speakers_approved: 2,
        submissions_with_slides: 10,
        submissions_with_recording: 8,
        submissions_with_repo: 6,
      },
      volunteers: {
        total_roles: 4,
        total_capacity: 12,
        approved_assignments: 10,
        completed_assignments: 8,
        no_show_assignments: 1,
        unique_volunteers: 8,
        role_fill_rate_pct: 75,
        completion_rate_pct: 88.9,
        volunteer_hours: 16,
      },
      resources: {
        published_curated_resources: 5,
        total_federated_resources: 15,
        curated_access_count: 40,
        derived_access_count: 20,
        total_resource_accesses: 60,
        healthy_resources: 15,
        broken_resources: 0,
        top_categories: [],
      },
      topics: {
        total_requests: 10,
        open_requests: 5,
        accepted_for_cfp_requests: 2,
        scheduled_requests: 1,
        delivered_requests: 2,
        total_votes: 50,
        unique_voters: 25,
        delivery_rate_pct: 20,
        top_topics: [],
      },
      engagement: {
        total_qa_questions: 64,
        answered_qa_questions: 50,
        total_reactions: 180,
        total_polls: 6,
        total_poll_votes: 90,
        total_feedback_responses: 150,
        avg_feedback_rating: 4.8,
        total_photo_albums: 2,
        total_photos: 24,
      },
      attribution_channels: [],
      ops_friction: {
        pending_applications_count: 10,
        rejected_applications_count: 5,
        waitlisted_registrations_count: 0,
        cancelled_registrations_count: 8,
        reconfirmation_requested_count: 100,
        reconfirmation_confirmed_count: 90,
        reconfirmation_declined_count: 4,
        reconfirmation_expired_count: 0,
        no_show_count: 84,
        no_show_rate_pct: 20,
        median_approval_latency_hours: 2.5,
      },
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/me') return jsonResp(makeMemberUser('admin'));
      if (url.startsWith('/api/v1/admin/analytics/overview')) return jsonResp(overview);
      if (url.startsWith('/api/v1/admin/series')) return jsonResp({ data: [] });
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/analytics']}>
        <AuthProvider>
          <AdminAnalyticsPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    const cohortSummary = await screen.findByText('Monthly attendee cohorts');
    expect(cohortSummary.closest('details')).toBeInTheDocument();
    expect(cohortSummary.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(cohortSummary);
    expect(cohortSummary.closest('details')).toHaveAttribute('open');
    expect(screen.getAllByText('2026-11').length).toBeGreaterThan(0);

    expect(screen.getByText('42.5%')).toBeInTheDocument();
    const firstSeries = screen.getByText('Rust Da Nang');
    expect(screen.getByText('85%')).toBeInTheDocument();
    expect(screen.queryByText('Series 11')).toBeNull();
    const series = screen.getByRole('region', { name: 'Series performance' });
    const [top, bottom] = within(series).getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(firstSeries) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(firstSeries) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(top.parentElement).toHaveFocus();
    expect(screen.getByText('Series 11')).toBeInTheDocument();

    const cohorts = screen.getByRole('region', { name: 'Monthly attendee cohorts' });
    const [cohortTop, cohortBottom] = within(cohorts).getAllByRole('navigation', { name: 'Pagination' });
    const cohortTable = within(cohorts).getByRole('table');
    expect(cohortTop.compareDocumentPosition(cohortTable) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(cohortBottom.compareDocumentPosition(cohortTable) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(within(cohortTable).queryByText('2026-01')).toBeNull();
    fireEvent.click(within(cohortBottom).getByRole('button', { name: 'Next' }));
    expect(cohortTop.parentElement).toHaveFocus();
    expect(within(cohortTable).getByText('2026-01')).toBeInTheDocument();
    expect(screen.getByText('Series 11')).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('Lookback window'), { target: { value: '6' } });
    expect(screen.getByText('Rust Da Nang')).toBeInTheDocument();
    expect(within(cohortTable).getByText('2026-11')).toBeInTheDocument();
  });
});
