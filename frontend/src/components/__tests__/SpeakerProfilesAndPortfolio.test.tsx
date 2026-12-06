import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { SpeakerProfileCard } from '../account/SpeakerProfileCard';
import { ProgramTab } from '../events/ProgramTab';
import { SpeakerCard } from '../events/SpeakerCard';
import { PublicSpeakerAvatar } from '../speakers/PublicSpeakerAvatar';
import {
  HEADLINE_MAX_LENGTH,
  PROFILE_URL_MAX_LENGTH,
  SPEAKER_BIO_MAX_LENGTH,
  toSafeHttpsHref,
  validateHeadline,
  validateHttpsProfileUrl,
  validateSpeakerBio,
} from '../../lib/validation';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { PublicProgramItemView, SpeakerPortfolioView, UserView } from '../../types/api';

const BASE_USER: UserView = {
  id: '11111111-1111-4111-8111-111111111111',
  email: 'speaker@example.com',
  name: 'Minh Nguyen',
  role: 'user',
  status: 'active',
  email_verified: true,
  email_ownership: { status: 'proven', verified_at: '2026-01-01T00:00:00Z' },
  verification: { status: 'verified', method: 'email_link', verified_at: '2026-01-01T00:00:00Z' },
  pending_email_change: null,
  avatar_version: '2',
  avatar: null,
  has_password: true,
  mfa_enabled: false,
  mfa_enabled_at: null,
  headline: 'Principal Systems Engineer',
  default_speaker_bio: 'Distributed systems & Rust contributor.',
  github_url: 'https://github.com/minh-rust',
  linkedin_url: 'https://www.linkedin.com/in/minh-rust',
  website_url: 'https://minh.dev',
  technical_interests: [],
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
  created_at: '2026-01-01T00:00:00Z',
};

function makeJsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('Finding 18: Speaker Profile Defaults, Public Avatars & Speaker Portfolio', () => {
  beforeEach(() => {
    setCsrfToken('csrf-speaker');
  });

  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('validates headline, bio, and strict https:// profile URLs', () => {
    expect(validateHeadline('')).toBeNull();
    expect(validateHeadline('Senior Architect')).toBeNull();
    expect(validateHeadline('Line 1\nLine 2')).toBeNull();
    expect(validateHeadline('a'.repeat(HEADLINE_MAX_LENGTH + 1))).toBeTruthy();

    expect(validateSpeakerBio('')).toBeNull();
    expect(validateSpeakerBio('Multi-line\nbio text')).toBeNull();
    expect(validateSpeakerBio('b'.repeat(SPEAKER_BIO_MAX_LENGTH + 1))).toBeTruthy();

    expect(validateHttpsProfileUrl('')).toBeNull();
    expect(validateHttpsProfileUrl('   ')).toBeNull();
    expect(validateHttpsProfileUrl('https://github.com/octocat')).toBeNull();
    expect(validateHttpsProfileUrl('https://example.com:8443/path?x=1')).toBeNull();

    expect(validateHttpsProfileUrl('http://github.com/octocat')).toMatch(/https:\/\//i);
    expect(validateHttpsProfileUrl('javascript:alert(1)')).toBeTruthy();
    expect(validateHttpsProfileUrl('data:text/html,hi')).toBeTruthy();
    expect(validateHttpsProfileUrl('ftp://example.com')).toBeTruthy();
    expect(validateHttpsProfileUrl('github.com/octocat')).toBeTruthy();
    expect(validateHttpsProfileUrl('https://exa mple.com')).toBeTruthy();
    expect(validateHttpsProfileUrl('https://example.com/\u0000bad')).toBeTruthy();
    expect(validateHttpsProfileUrl(`https://${'a'.repeat(PROFILE_URL_MAX_LENGTH)}`)).toBeTruthy();

    expect(toSafeHttpsHref('  https://example.com/bio  ')).toBe('https://example.com/bio');
    expect(toSafeHttpsHref('http://example.com')).toBeNull();
    expect(toSafeHttpsHref('javascript:alert(1)')).toBeNull();
    expect(toSafeHttpsHref('data:text/html,hi')).toBeNull();
    expect(toSafeHttpsHref('//evil.com')).toBeNull();
    expect(toSafeHttpsHref('')).toBeNull();
    expect(toSafeHttpsHref(null)).toBeNull();
  });

  it('loads SpeakerProfileCard without premature errors, blocks http:// client-side, saves and clears defaults, and renders server field errors cleanly', async () => {
    const onUserUpdated = vi.fn();
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me' && init?.method === 'PATCH') {
        const parsed = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        if (parsed.website_url === 'https://rejected-by-server.example') {
          return makeJsonResponse(
            {
              error: 'validation_failed',
              description: 'Invalid fields',
              errors: {
                website_url: [
                  {
                    code: 'https_required',
                    message: '',
                    params: {},
                  },
                ],
              },
            },
            422,
          );
        }
        return makeJsonResponse({
          ...BASE_USER,
          headline: parsed.headline ?? null,
          default_speaker_bio: parsed.default_speaker_bio ?? null,
          github_url: parsed.github_url ?? null,
          website_url: parsed.website_url ?? null,
        });
      }
      return makeJsonResponse({}, 404);
    });

    const { container } = render(
      <SpeakerProfileCard user={BASE_USER} onUserUpdated={onUserUpdated} />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Edit speaker profile' }));
    const headlineInput = screen.getByLabelText('Headline') as HTMLInputElement;
    const bioInput = screen.getByLabelText('Default speaker bio') as HTMLTextAreaElement;
    const githubInput = screen.getByLabelText('GitHub URL') as HTMLInputElement;
    expect(screen.queryByLabelText('LinkedIn URL')).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Edit LinkedIn URL' })).toHaveAttribute('href', '#profile-linkedin');
    const websiteInput = screen.getByLabelText('Personal website') as HTMLInputElement;

    expect(headlineInput.value).toBe('Principal Systems Engineer');
    expect(bioInput.value).toBe('Distributed systems & Rust contributor.');
    expect(githubInput.value).toBe('https://github.com/minh-rust');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    // Client-side http:// block without calling network
    fireEvent.change(githubInput, { target: { value: 'http://github.com/insecure' } });
    fireEvent.click(screen.getByRole('button', { name: /Save speaker profile/i }));
    await waitFor(() => {
      expect(
        screen.getByText('GitHub URL must be a valid URL starting with https://.'),
      ).toBeInTheDocument();
    });
    expect(fetchSpy).not.toHaveBeenCalled();
    await waitFor(() => expect(githubInput).toHaveFocus());

    // Server-side 422 field error surface
    fireEvent.change(githubInput, { target: { value: 'https://github.com/minh-rust' } });
    fireEvent.change(websiteInput, { target: { value: 'https://rejected-by-server.example' } });
    fireEvent.click(screen.getByRole('button', { name: /Save speaker profile/i }));
    await waitFor(() => {
      expect(screen.getByText('Links must use https://.')).toBeInTheDocument();
      expect(websiteInput).toHaveFocus();
    });

    // Save updated values and clear the website.
    fireEvent.change(headlineInput, { target: { value: 'Staff Rust Engineer' } });
    fireEvent.change(websiteInput, { target: { value: '' } });
    expect(screen.queryByText('Links must use https://.')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Save speaker profile/i }));

    await waitFor(() => {
      expect(screen.getByText('Speaker profile updated.')).toBeInTheDocument();
    });
    expect(onUserUpdated).toHaveBeenCalledTimes(1);
    const updatedUserArg = onUserUpdated.mock.calls[0][0] as UserView;
    expect(updatedUserArg.headline).toBe('Staff Rust Engineer');
    expect(updatedUserArg.linkedin_url).toBe(BASE_USER.linkedin_url);
    expect(JSON.parse(String(fetchSpy.mock.calls.at(-1)?.[1]?.body))).not.toHaveProperty('linkedin_url');
    expect(updatedUserArg.website_url).toBeNull();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('prefills speaker_bio on ApplyToSpeakPage, submits save_as_default_bio, and refreshes AuthContext', async () => {
    setCsrfToken('csrf-speaker');
    let currentMe: UserView = {
      ...BASE_USER,
      profile: {
        ...BASE_USER.profile,
        occupation_status: 'working',
        cloud_experience_band: 'gt_5',
        job_title: 'Principal Systems Engineer',
        linkedin_url: BASE_USER.linkedin_url,
        facebook_url: 'https://www.facebook.com/minh',
        complete: true,
      },
    };
    const captured = {
      body: null as Record<string, unknown> | null,
    };
    let meFetchCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        meFetchCount += 1;
        return makeJsonResponse(currentMe);
      }
      if (url === '/api/v1/events/evt-1') {
        return makeJsonResponse({
          id: 'evt-1',
          title: 'Rust Systems Conf',
          description: 'Annual conference',
          starts_at: '2026-12-01T09:00:00Z',
          ends_at: '2026-12-01T17:00:00Z',
          location_type: 'offline',
          venue_name: 'Hanoi Hall',
          online_url: null,
          capacity: 100,
          status: 'published',
          max_speakers: 5,
          speaker_slots: 5,
          approved_speaker_count: 1,
          registered_count: 10,
          is_full: false,
          registration_open: true,
          speaker_application_open: true,
          registration_window: { is_open: true, opens_at: null, closes_at: null },
          speaker_application_window: { is_open: true, opens_at: null, closes_at: null },
          viewer: null,
          tags: ['Rust'],
          banner_url: null,
          created_at: '2026-01-01T00:00:00Z',
        });
      }
      if (url === '/api/v1/events/evt-1/speaker-submissions' && init?.method === 'POST') {
        const parsedBody = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        captured.body = parsedBody;
        currentMe = {
          ...currentMe,
          default_speaker_bio: String(parsedBody.speaker_bio ?? ''),
        };
        return makeJsonResponse(
          {
            id: 'sub-99',
            event_id: 'evt-1',
            topic_title: parsedBody.topic_title,
            topic_description: parsedBody.topic_description ?? null,
            speaker_bio: parsedBody.speaker_bio ?? null,
            tags: ['Rust'],
            estimated_duration_minutes: 30,
            status: 'pending',
            notes_to_admin: null,
            speaker_share_slides: false,
            slides_shared_with_participants: false,
            submitted_at: '2026-11-20T00:00:00Z',
            updated_at: '2026-11-20T00:00:00Z',
          },
          201,
        );
      }
      return makeJsonResponse({ error: { code: 'not_found', message: 'Not found' } }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/events/evt-1/apply']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    // Step 1: Topic content
    const topicInput = (await screen.findByLabelText(/Topic title/i)) as HTMLInputElement;
    fireEvent.change(topicInput, {
      target: { value: 'Lock-free Queues in Rust' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));

    // Step 2: Speaker profile prefill + save as default checkbox
    const bioField = (await screen.findByLabelText(/^Speaker bio/i)) as HTMLTextAreaElement;
    expect(bioField.value).toBe('Distributed systems & Rust contributor.');
    expect(
      screen.getByText(/Pre-filled from your default speaker profile/i),
    ).toBeInTheDocument();

    fireEvent.change(bioField, {
      target: { value: 'Updated bio saved from proposal form.' },
    });

    const saveDefaultCheckbox = screen.getByRole('checkbox', {
      name: /Save this bio as my default speaker bio for future events/i,
    });
    fireEvent.click(saveDefaultCheckbox);

    const formEl = container.querySelector('form');
    expect(formEl).not.toBeNull();
    expect(formEl?.querySelectorAll('[style]')).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));

    // Step 3: Confirm & submit
    const consentCheckbox = await screen.findByRole('checkbox', {
      name: /I confirm that this information is accurate/i,
    });
    fireEvent.click(consentCheckbox);

    const meCountBeforeSubmit = meFetchCount;
    fireEvent.click(screen.getByRole('button', { name: /Submit a talk/i }));

    await waitFor(() => {
      expect(captured.body).not.toBeNull();
    });
    expect(captured.body?.save_as_default_bio).toBe(true);
    expect(captured.body?.speaker_bio).toBe('Updated bio saved from proposal form.');

    await waitFor(() => {
      expect(meFetchCount).toBeGreaterThan(meCountBeforeSubmit);
    });
  });

  it('renders PublicSpeakerAvatar with lazy loading, error fallback, and rejects unsafe avatar URLs', () => {
    const { container, rerender } = render(
      <PublicSpeakerAvatar
        name="Lan Pham"
        avatarUrl="/api/v1/speakers/spk-1/avatar/av-1"
        size="sm"
        alt="Lan Pham"
      />,
    );

    const img = screen.getByRole('img', { name: 'Lan Pham' }) as HTMLImageElement;
    expect(img).toHaveAttribute('src', '/api/v1/speakers/spk-1/avatar/av-1');
    expect(img).toHaveAttribute('loading', 'lazy');
    expect(img).toHaveAttribute('width', '32');
    expect(img).toHaveAttribute('height', '32');
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    fireEvent.error(img);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(screen.getByText('LP')).toBeInTheDocument();

    rerender(<PublicSpeakerAvatar name="Evil Host" avatarUrl="//evil.com/a.png" />);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(screen.getByText('EH')).toBeInTheDocument();

    rerender(<PublicSpeakerAvatar name="Wrong Api" avatarUrl="/api/v1/users/1/avatar" />);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(screen.getByText('WA')).toBeInTheDocument();
  });

  it('renders ProgramTab with avatars, conditional portfolio links, and sanitized https:// social pills without inline styles', () => {
    const items: PublicProgramItemView[] = [
      {
        submission_id: 'sub-1',
        topic_title: 'Async Rust Deep Dive',
        topic_description: 'Tokio runtime internals',
        estimated_duration_minutes: 45,
        tags: ['Rust'],
        session_starts_at: '2026-12-01T10:00:00Z',
        session_ends_at: '2026-12-01T10:45:00Z',
        session_room: 'Hall A',
        display_order: 1,
        speaker: {
          id: 'spk-portfolio',
          name: 'An Tran',
          headline: 'Rust Maintainer',
          bio: 'Writes async runtimes.',
          avatar_url: '/api/v1/speakers/spk-portfolio/avatar/av-99',
          github_url: 'https://github.com/antran',
          linkedin_url: 'http://linkedin.com/in/insecure',
          website_url: 'javascript:alert(1)',
          has_portfolio: true,
        },
        shared_slide: null,
        recording_url: null,
        repo_url: null,
        co_speakers: [],
      },
      {
        submission_id: 'sub-2',
        topic_title: 'No Portfolio Talk',
        topic_description: null,
        estimated_duration_minutes: 30,
        tags: [],
        session_starts_at: null,
        session_ends_at: null,
        session_room: null,
        display_order: 2,
        speaker: {
          id: 'spk-no-portfolio',
          name: 'Binh Le',
          headline: null,
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: 'https://binhle.dev',
          has_portfolio: false,
        },
        shared_slide: null,
        recording_url: null,
        repo_url: null,
        co_speakers: [],
      },
    ];

    const { container } = render(
      <MemoryRouter>
        <ProgramTab
          eventId="evt-1"
          program={{
            data: items,
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: items.length },
          }}
          loading={false}
          error={null}
          onPageChange={vi.fn()}
        />
        {items.map((item) => (
          <SpeakerCard key={item.submission_id} speaker={item.speaker} />
        ))}
      </MemoryRouter>,
    );

    const portfolioLink = screen.getByRole('link', { name: 'An Tran' });
    expect(portfolioLink).toHaveAttribute('href', '/speakers/spk-portfolio');
    expect(screen.queryByRole('link', { name: 'Binh Le' })).not.toBeInTheDocument();
    expect(screen.getByText('Binh Le')).toBeInTheDocument();
    expect(screen.getByText('Rust Maintainer')).toBeInTheDocument();

    const avatarImg = container.querySelector(
      'img[src="/api/v1/speakers/spk-portfolio/avatar/av-99"]',
    );
    expect(avatarImg).not.toBeNull();
    expect(screen.getByText('BL')).toBeInTheDocument();

    // Only safe https links rendered; http:// and javascript: dropped
    const ghLink = screen.getByRole('link', { name: 'GitHub' });
    expect(ghLink).toHaveAttribute('href', 'https://github.com/antran');
    expect(ghLink).toHaveAttribute('rel', 'noopener noreferrer');
    expect(screen.queryByRole('link', { name: 'LinkedIn' })).not.toBeInTheDocument();

    const websiteLink = screen.getByRole('link', { name: 'Website' });
    expect(websiteLink).toHaveAttribute('href', 'https://binhle.dev/');
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('renders SpeakerPortfolioPage for active speakers with slide download and shows empty 404 state cleanly', async () => {
    const portfolio: SpeakerPortfolioView = {
      speaker: {
        id: 'spk-1',
        name: 'Hoa Vo',
        headline: 'Database Kernel Architect',
        bio: 'Building PostgreSQL extensions.',
        avatar_url: '/api/v1/speakers/spk-1/avatar/av-55',
        github_url: 'https://github.com/hoavo',
        linkedin_url: 'https://www.linkedin.com/in/hoavo',
        website_url: 'http://unsafe.example',
      },
      total_talks: 1,
      public_member_profile_url: null,
      talks: [
        {
          submission_id: 'sub-slide-1',
          topic_title: 'MVCC Internals',
          topic_description: 'Deep dive into **MVCC snapshots**.',
          tags: ['Postgres', 'Storage'],
          estimated_duration_minutes: 40,
          session_starts_at: '2026-12-01T13:00:00Z',
          session_ends_at: '2026-12-01T13:40:00Z',
          session_room: 'Room B',
          event: {
            id: 'evt-pub-1',
            title: 'PGDay Vietnam',
            starts_at: '2026-12-01T08:00:00Z',
            ends_at: '2026-12-01T18:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            location_type: 'hybrid',
            venue_name: 'Saigon Tech Hub',
            status: 'published',
          },
          shared_slide: {
            original_filename: 'mvcc-slides.pdf',
            file_kind: 'pdf',
            size_bytes: 204800,
            can_download: true,
          },
          recording_url: null,
          repo_url: null,
        },
      ],
    };

    const windowOpenSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/speakers/spk-1') {
        return makeJsonResponse(portfolio);
      }
      if (url === '/api/v1/speakers/missing-or-suspended') {
        return makeJsonResponse(
          { error: { code: 'not_found', message: 'Speaker not found' } },
          404,
        );
      }
      if (url === '/api/v1/events/evt-pub-1/program/sub-slide-1/slides/download-url') {
        return makeJsonResponse({
          url: 'https://minio.local/mvcc-slides.pdf?sig=ok',
          expires_in_seconds: 300,
        });
      }
      return makeJsonResponse({}, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/speakers/spk-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Hoa Vo' })).toBeInTheDocument();
    expect(screen.getByText('Database Kernel Architect')).toBeInTheDocument();
    expect(screen.getByText('Building PostgreSQL extensions.')).toBeInTheDocument();
    expect(screen.getByText('MVCC Internals')).toBeInTheDocument();
    expect(screen.getByText('PGDay Vietnam')).toBeInTheDocument();
    expect(screen.getByText('#Postgres')).toBeInTheDocument();
    expect(screen.getByText('mvcc-slides.pdf')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'GitHub' })).toHaveAttribute(
      'href',
      'https://github.com/hoavo',
    );
    expect(screen.queryByRole('link', { name: 'Website' })).not.toBeInTheDocument();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: /Download slides/i }));
    await waitFor(() => {
      expect(windowOpenSpy).toHaveBeenCalledWith(
        'https://minio.local/mvcc-slides.pdf?sig=ok',
        '_blank',
        'noopener,noreferrer',
      );
    });

    const notFoundView = render(
      <MemoryRouter initialEntries={['/speakers/missing-or-suspended']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(
      await within(notFoundView.container).findByText('Speaker profile not found'),
    ).toBeInTheDocument();
    expect(
      within(notFoundView.container).getByRole('link', { name: /Browse events/i }),
    ).toHaveAttribute('href', '/events');
    expect(notFoundView.container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('renders AdminSubmissionDetailPage applicant headline, bio, and sanitized https:// links', async () => {
    setCsrfToken('csrf-admin');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return makeJsonResponse({ ...BASE_USER, role: 'admin' });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-admin-1') {
        return makeJsonResponse({
          id: 'sub-admin-1',
          event: {
            id: 'evt-1',
            title: 'Rust Systems Conf',
            starts_at: '2026-12-01T09:00:00Z',
            ends_at: '2026-12-01T17:00:00Z',
            location_type: 'offline',
            status: 'published',
          },
          applicant: {
            id: 'spk-1',
            name: 'Applicant Name',
            email: 'applicant@example.com',
            headline: 'Cloud Infrastructure Lead',
            bio: 'Maintains Kubernetes networking drivers.',
            github_url: 'https://github.com/applicant',
            linkedin_url: 'https://www.linkedin.com/in/applicant',
            website_url: 'javascript:alert(1)',
          },
          topic_title: 'eBPF Packet Filtering',
          topic_description: 'Practical kernel tracing.',
          speaker_bio: 'Submission specific bio.',
          tags: ['eBPF'],
          estimated_duration_minutes: 30,
          status: 'pending',
          notes_to_admin: null,
          speaker_share_slides: false,
          slides_shared_with_participants: false,
          session_starts_at: null,
          session_ends_at: null,
          session_room: null,
          submitted_at: '2026-11-19T10:00:00Z',
          reviewed_at: null,
          review_note: null,
          approved_by: null,
          approved_at: null,
          approval_note: null,
          reviewed_from_status: null,
          has_checked_in: false,
          review: {
            can_approve: true,
            can_request_changes: true,
            can_reject: true,
            can_revoke: true,
            approve_blocked_reason: null,
            request_changes_blocked_reason: null,
            reject_blocked_reason: null,
            revoke_blocked_reason: null,
          },
          active_restriction: null,
        });
      }
      if (url.endsWith('/files')) {
        return makeJsonResponse({ files: [], data: [] });
      }
      return makeJsonResponse({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-admin-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Cloud Infrastructure Lead')).toBeInTheDocument();
    expect(screen.getByText('Maintains Kubernetes networking drivers.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'GitHub' })).toHaveAttribute(
      'href',
      'https://github.com/applicant',
    );
    expect(screen.getByRole('link', { name: 'LinkedIn' })).toHaveAttribute(
      'href',
      'https://www.linkedin.com/in/applicant',
    );
    expect(screen.queryByRole('link', { name: 'Website' })).not.toBeInTheDocument();
    const applicantBlock = screen.getByText('Speaker applicant').parentElement!;
    expect(applicantBlock.querySelectorAll('[style]')).toHaveLength(0);
  });
});
