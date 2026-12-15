import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { EventRecommendationsResponse, RecommendedEventItemView, UserView } from '@/types/api';
import { EventsDiscoveryPage } from '@/pages/public/EventsDiscoveryPage';
import * as auth from '@/context/AuthContext';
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
  it('keeps the Home shelf and limits its reason chips', async () => {
    mockRecommendations({
      mode: 'personalized', personalization_enabled: true, has_profile_interests: true,
      data: [makeRecommendedItem()],
    });
    render(<MemoryRouter><RecommendedEventsSection authReady user={makeUser()} /></MemoryRouter>);
    expect(await screen.findByRole('heading', { name: 'Recommended for you' })).toBeInTheDocument();
    expect(screen.getByText('Matches your interest: serverless')).toBeInTheDocument();
    expect(screen.getByText('Matches series you follow: Cloud Vietnam')).toBeInTheDocument();
    expect(screen.getByText('Happening soon')).toBeInTheDocument();
    expect(screen.queryByText('Limited seats left')).toBeNull();
  });

  it.each(['personalized', 'popular_fallback', 'opted_out', 'error'] as const)(
    'keeps a single Discovery row and applies the %s recommendation state',
    async (mode) => {
      const user = makeUser({
        technical_interests: mode === 'popular_fallback' ? [] : ['serverless'],
        personalization_enabled: mode !== 'opted_out',
      });
      vi.spyOn(auth, 'useOptionalAuth').mockReturnValue({
        user, loading: false,
      } as ReturnType<typeof auth.useOptionalAuth>);
      const event = makeRecommendedItem({
        speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      });
      vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
        const url = String(input);
        if (url.includes('/recommendations')) {
          return mode === 'error' ? Response.json({}, { status: 500 }) : Response.json({
            mode, personalization_enabled: mode !== 'opted_out',
            has_profile_interests: mode !== 'popular_fallback', data: [event],
          });
        }
        return Response.json({ data: url.includes('/series') ? [] : [event], meta: {
          page: 1, page_size: 20, total_items: 1, total_pages: 1,
        } });
      });
      render(<MemoryRouter><EventsDiscoveryPage /></MemoryRouter>);
      expect(await screen.findByRole('link', { name: new RegExp(event.title) })).toBeInTheDocument();
      expect(screen.getAllByRole('link', { name: new RegExp(event.title) })).toHaveLength(1);
      expect(screen.getByText('Attendee applications open')).toBeInTheDocument();
      expect(screen.queryByText('Accepting talk proposals')).toBeNull();
      const profile = (await screen.findAllByRole('link')).filter((link) => link.getAttribute('href')?.startsWith('/me/profile#'));
      expect(profile).toHaveLength(1);
      expect(profile[0]).toHaveAttribute('href', '/me/profile#' + (mode === 'popular_fallback' ? 'technical-interests' : 'personalization'));
      await waitFor(() => {
        const chip = screen.queryByText('Matches your interest: serverless');
        if (mode === 'personalized') expect(chip).toBeInTheDocument();
        if (mode === 'opted_out' || mode === 'error') expect(chip).toBeNull();
      });
    },
  );
});
