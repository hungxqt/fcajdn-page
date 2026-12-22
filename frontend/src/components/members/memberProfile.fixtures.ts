import type { MemberProfileView } from '../../types/api';

/** A public member profile for Vitest suites. */
export function memberProfile(overrides: Partial<MemberProfileView> = {}): MemberProfileView {
  const id = overrides.id ?? '22222222-2222-4222-8222-222222222222';
  return {
    id,
    name: 'Minh Builder',
    headline: 'AWS Community Lead',
    avatar_url: null,
    member_since: '2025-05-01T00:00:00Z',
    is_owner: false,
    is_owner_preview: false,
    public_profile_enabled: true,
    member_bio: 'Passionate about serverless systems.',
    interest_tags: ['aws-lambda', 'rust'],
    expertise_tags: ['aws-cdk'],
    visibility: {
      show_bio_and_tags: true,
      show_professional_info: true,
      show_links: false,
      show_attendance_history: true,
      show_speaking_history: true,
      show_certificates: true,
      show_badges: true,
      show_volunteering: true,
    },
    professional_info: null,
    links: null,
    speaker_portfolio_url: null,
    summary: {
      events_attended_count: 4,
      talks_given_count: 2,
      volunteers_completed_count: 1,
      certificates_count: 1,
      badges_earned_count: 1,
    },
    sections: {
      attendance_history: null,
      speaking_history: null,
      volunteer_history: null,
      certificates: null,
      badges: null,
    },
    ...overrides,
  };
}
