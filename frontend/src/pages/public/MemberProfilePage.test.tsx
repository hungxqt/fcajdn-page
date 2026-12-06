import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import type { MemberProfileActivityPageView, MemberProfileView } from '../../types/api';
import { MemberProfilePage } from './MemberProfilePage';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const MEMBER_ID = '22222222-2222-4222-8222-222222222222';

const SAMPLE_PROFILE: MemberProfileView = {
  id: MEMBER_ID,
  name: 'Minh Builder',
  headline: 'AWS Community Lead',
  avatar_url: null,
  member_since: '2025-05-01T00:00:00Z',
  is_owner: true,
  is_owner_preview: true,
  public_profile_enabled: false,
  member_bio: 'Passionate about serverless systems.',
  interest_tags: ['aws-lambda', 'rust'],
  expertise_tags: ['aws-cdk'],
  visibility: {
    show_bio_and_tags: true,
    show_professional_info: true,
    show_links: false,
    show_attendance_history: false,
    show_speaking_history: true,
    show_certificates: true,
    show_badges: true,
    show_volunteering: true,
  },
  professional_info: {
    occupation_status: 'working',
    job_title: 'Staff Engineer',
    company_name: 'Cloud Da Nang',
    cloud_experience_band: '3_5',
  },
  links: null,
  speaker_portfolio_url: `/speakers/${MEMBER_ID}`,
  summary: {
    events_attended_count: null,
    talks_given_count: 2,
    volunteers_completed_count: 1,
    certificates_count: 1,
    badges_earned_count: 1,
  },
  sections: {
    attendance_history: null,
    speaking_history: [
      {
        submission_id: 'sub-1',
        role: 'speaker',
        topic_title: 'EventBridge Architecture',
        tags: ['serverless'],
        event_id: 'ev-1',
        event_title: 'Community Day 1',
        event_starts_at: '2026-10-01T02:00:00Z',
        event_ends_at: '2026-10-01T04:00:00Z',
        shared_slide: null,
      },
    ],
    volunteer_history: [
      {
        assignment_id: 'va-1',
        role_title: 'Registration Desk',
        event_id: 'ev-1',
        event_title: 'Community Day 1',
        event_starts_at: '2026-10-01T02:00:00Z',
        event_ends_at: '2026-10-01T04:00:00Z',
      },
    ],
    certificates: [
      {
        id: 'cert-1',
        certificate_code: 'CERT-2026-ABC1',
        role_kind: 'speaker',
        event_id: 'ev-1',
        event_title: 'Community Day 1',
        topic_title: 'EventBridge Architecture',
        issued_at: '2026-10-02T00:00:00Z',
        verify_url: '/certificates/CERT-2026-ABC1',
      },
    ],
    badges: [
      {
        id: 'badge-1',
        slug: 'first-volunteer',
        name: 'First Volunteer',
        description: 'Completed first volunteer shift.',
        icon_key: 'heart',
        awarded_at: '2026-10-02T00:00:00Z',
        event_id: 'ev-1',
      },
    ],
  },
};

function renderAtMember(memberId: string) {
  return render(
    <MemoryRouter initialEntries={[`/members/${memberId}`]}>
      <Routes>
        <Route path="/members/:memberId" element={<MemberProfilePage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('MemberProfilePage', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    cleanup();
  });

  it('renders clean anti-enumeration 404 screen when member profile is private or missing', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      jsonResponse({ error: 'not_found' }, 404),
    );

    renderAtMember(MEMBER_ID);

    expect(
      await screen.findByText('Member profile not found'),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Browse community events' })).toHaveAttribute(
      'href',
      '/events',
    );
  });

  it('renders owner preview banner, hides disabled sections, switches ARIA tabs, and loads next activity page', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
      if (url.endsWith(`/api/v1/members/${MEMBER_ID}`)) {
        return jsonResponse(SAMPLE_PROFILE);
      }
      if (url.includes(`/api/v1/members/${MEMBER_ID}/activity`) && url.includes('tab=speaking')) {
        const page2: MemberProfileActivityPageView = {
          tab: 'speaking',
          attendance: null,
          speaking: [
            {
              submission_id: 'sub-2',
              role: 'co_speaker',
              topic_title: 'Multi-Region CDK Pipelines',
              tags: ['aws-cdk'],
              event_id: 'ev-2',
              event_title: 'Community Day 2',
              event_starts_at: '2026-09-01T02:00:00Z',
              event_ends_at: '2026-09-01T04:00:00Z',
              shared_slide: null,
            },
          ],
          volunteering: null,
          certificates: null,
          badges: null,
          meta: { page: 2, page_size: 20, total_pages: 2, total_items: 2 },
        };
        return jsonResponse(page2);
      }
      return jsonResponse({}, 404);
    });

    renderAtMember(MEMBER_ID);

    expect(await screen.findByRole('heading', { name: 'Minh Builder' })).toBeInTheDocument();
    expect(screen.getByText(/Owner preview mode/i)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Speaker Portfolio/i })).toHaveAttribute(
      'href',
      `/speakers/${MEMBER_ID}`,
    );

    // Hidden attendance tab and counter must not be present.
    expect(screen.queryByRole('tab', { name: /Attended/i })).not.toBeInTheDocument();

    // Speaking tab is active first and paginates on Load more.
    expect(screen.getByText('EventBridge Architecture')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Load more' }));
    expect(await screen.findByText('Multi-Region CDK Pipelines')).toBeInTheDocument();

    // Keyboard Right arrow navigates to Volunteering tab cleanly.
    const speakingTab = screen.getByRole('tab', { name: /Speaking/i });
    fireEvent.keyDown(speakingTab, { key: 'ArrowRight' });
    expect(screen.getByText('Registration Desk')).toBeInTheDocument();

    // Certificates tab exposes verification link and P1-F02 Share card button for owner.
    fireEvent.click(screen.getByRole('tab', { name: /Certificates/i }));
    await waitFor(() => {
      expect(screen.getByRole('link', { name: 'Verify' })).toHaveAttribute(
        'href',
        '/certificates/CERT-2026-ABC1',
      );
      expect(screen.getByRole('button', { name: /Share card/i })).toBeInTheDocument();
    });
  });
});
