import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { EventRecommendationsResponse, RecommendedEventItemView, UserView } from '@/types/api';
import { RecommendedEventsSection } from './RecommendedEventsSection';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'member@example.com',
    name: 'Lan Nguyen',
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
    technical_interests: ['serverless'],
    personalization_enabled: true,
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

function makeRecommendedItem(
  overrides: Partial<RecommendedEventItemView> = {},
): RecommendedEventItemView {
  return {
    id: 'ev-1',
    title: 'Serverless Da Nang Deep Dive',
    status: 'published',
    starts_at: '2027-01-10T02:00:00Z',
    ends_at: '2027-01-10T04:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Cloud Hub', venue_address: 'Da Nang', online_url: null },
    capacity: 60,
    registered_count: null,
    seats_remaining: null,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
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
    series: {
      id: 'series-1',
      slug: 'cloud-vietnam',
      title: 'Cloud Vietnam',
      region: 'Central Vietnam',
      is_archived: false,
    },
    topic_tags: ['serverless'],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    reasons: [
      { kind: 'profile_interest', label: 'Matches your interest: serverless' },
      { kind: 'followed_series', label: 'Matches series you follow: Cloud Vietnam' },
      { kind: 'upcoming_soon', label: 'Happening soon' },
      { kind: 'seats_limited', label: 'Limited seats left' },
    ],
    ...overrides,
  };
}

function mockRecommendations(recResponse: EventRecommendationsResponse) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
    return new Response(JSON.stringify(recResponse), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  });
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('RecommendedEventsSection', () => {
  it('renders personalized cards with up to 3 reason chips and hides when hidden=true', async () => {
    const user = makeUser();
    mockRecommendations({
      mode: 'personalized',
      personalization_enabled: true,
      has_profile_interests: true,
      data: [makeRecommendedItem()],
    });

    const { rerender } = render(
      <MemoryRouter>
        <RecommendedEventsSection variant="discovery" authReady user={user} />
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: 'Recommended for you' }),
    ).toBeInTheDocument();
    expect(screen.getByText('Serverless Da Nang Deep Dive')).toBeInTheDocument();
    expect(screen.getByText('Matches your interest: serverless')).toBeInTheDocument();
    expect(screen.getByText('Matches series you follow: Cloud Vietnam')).toBeInTheDocument();
    expect(screen.getByText('Happening soon')).toBeInTheDocument();
    expect(screen.queryByText('Limited seats left')).not.toBeInTheDocument();

    rerender(
      <MemoryRouter>
        <RecommendedEventsSection variant="discovery" authReady user={user} hidden />
      </MemoryRouter>,
    );
    expect(screen.queryByRole('heading', { name: 'Recommended for you' })).not.toBeInTheDocument();
  });

  it('shows cold-start profile prompt in popular_fallback when signed-in user lacks profile interests', async () => {
    const user = makeUser({ technical_interests: [] });
    mockRecommendations({
      mode: 'popular_fallback',
      personalization_enabled: true,
      has_profile_interests: false,
      data: [
        makeRecommendedItem({
          reasons: [{ kind: 'popular_fallback', label: 'Popular in the community' }],
        }),
      ],
    });

    render(
      <MemoryRouter>
        <RecommendedEventsSection variant="discovery" authReady user={user} />
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: 'Popular upcoming events' }),
    ).toBeInTheDocument();
    const link = screen.getByRole('link', { name: 'Set interests in Profile' });
    expect(link).toHaveAttribute('href', '/me/profile#technical-interests');
  });

  it('renders opted-out chronological state on discovery and hides home shelf when opted out', async () => {
    const user = makeUser({ personalization_enabled: false });
    mockRecommendations({
      mode: 'opted_out',
      personalization_enabled: false,
      has_profile_interests: false,
      data: [makeRecommendedItem({ reasons: [] })],
    });

    render(
      <MemoryRouter>
        <RecommendedEventsSection variant="discovery" authReady user={user} />
        <RecommendedEventsSection variant="home" authReady user={user} />
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: 'Upcoming events (chronological)' }),
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: 'Recommended for you' })).not.toBeInTheDocument();
    });
    expect(screen.getByRole('link', { name: 'Manage personalization' })).toHaveAttribute(
      'href',
      '/me/profile#personalization',
    );
  });
});
