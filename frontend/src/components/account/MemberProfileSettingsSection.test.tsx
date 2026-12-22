import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { MemberProfileSettingsView, UserView } from '../../types/api';
import { MemberProfileSettingsSection } from './MemberProfileSettingsSection';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

const TEST_USER: UserView = {
  id: '11111111-1111-4111-8111-111111111111',
  email: 'member@example.test',
  name: 'Alice Builder',
  role: 'user',
  status: 'active',
  email_verified: true,
  created_at: '2026-01-01T00:00:00Z',
  email_ownership: {
    status: 'proven',
    verified_at: '2026-01-01T00:00:00Z',
  },
  verification: {
    status: 'verified',
    method: 'email_link',
    verified_at: '2026-01-01T00:00:00Z',
  },
  pending_email_change: null,
  avatar_version: '0',
  avatar: null,
  has_password: true,
  mfa_enabled: false,
  mfa_enabled_at: null,
  headline: 'Serverless Architect',
  default_speaker_bio: 'Speaker default bio',
  github_url: 'https://github.com/alice',
  linkedin_url: 'https://www.linkedin.com/in/alice',
  website_url: 'https://alice.example.com',
  technical_interests: ['aws-lambda'],
  personalization_enabled: true,
  profile: {
    occupation_status: 'working',
    school_name: null,
    cloud_experience_band: '1_3',
    job_title: 'Cloud Engineer',
    company_name: 'FCAJ Labs',
    linkedin_url: 'https://www.linkedin.com/in/alice',
    facebook_url: null,
    complete: true,
    missing_fields: [],
  },
};

const INITIAL_SETTINGS: MemberProfileSettingsView = {
  public_profile_enabled: false,
  public_url: `/members/${TEST_USER.id}`,
  member_bio: null,
  interest_tags: [],
  expertise_tags: [],
  visibility: {
    show_bio_and_tags: true,
    show_professional_info: true,
    show_links: true,
    show_attendance_history: true,
    show_speaking_history: true,
    show_certificates: true,
    show_badges: true,
    show_volunteering: true,
  },
  technical_interests: ['aws-lambda'],
  legacy_import_suggestion: {
    headline: 'Serverless Architect',
    bio: 'Speaker default bio',
    expertise: ['aws-cdk'],
    technical_interests: ['aws-lambda'],
  },
  leaderboard_opt_in: false,
  leaderboard_available: false,
};

function settingsFetch(
  initial: MemberProfileSettingsView,
  onPatch: (body: Record<string, unknown>) => MemberProfileSettingsView,
) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
    const method = (init?.method || 'GET').toUpperCase();
    if (url.endsWith('/api/v1/me/member-profile') && method === 'PATCH') {
      return jsonResponse(onPatch(JSON.parse(String(init?.body || '{}')) as Record<string, unknown>));
    }
    return jsonResponse(initial);
  });
}

describe('MemberProfileSettingsSection', () => {
  beforeEach(() => {
    setCsrfToken('test-csrf-token');
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('shows a rejected community save in its own section and keeps the bio draft', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) =>
      init?.method === 'PATCH'
        ? jsonResponse({ error: 'forbidden' }, 403)
        : jsonResponse(INITIAL_SETTINGS),
    );

    render(<MemoryRouter><MemberProfileSettingsSection user={TEST_USER} /></MemoryRouter>);
    const region = within(screen.getByRole('region', { name: 'Community membership profile' }));
    const save = region.getByRole('button', { name: 'Save community profile' });
    await waitFor(() => expect(save).toBeEnabled());
    const bio = region.getByLabelText('Member bio');
    fireEvent.change(bio, { target: { value: 'My community draft' } });
    fireEvent.click(save);
    expect(await region.findByRole('alert')).toHaveTextContent('You do not have permission to do this.');
    expect(bio).toHaveValue('My community draft');
    expect(region.getByText('Unsaved community profile changes')).toHaveAttribute('role', 'status');
  });

  it('reports edits and reversions to public profile, visibility, and both tag lists', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(jsonResponse(INITIAL_SETTINGS));
    const onDirtyChange = vi.fn();
    render(
      <MemoryRouter>
        <MemberProfileSettingsSection user={TEST_USER} onDirtyChange={onDirtyChange} />
      </MemoryRouter>,
    );
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save community profile' })).toBeEnabled());
    for (const name of ['Make my community profile public', 'Public developer links']) {
      const toggle = screen.getByRole('switch', { name });
      fireEvent.click(toggle);
      expect(onDirtyChange).toHaveBeenLastCalledWith(true);
      fireEvent.click(toggle);
      expect(onDirtyChange).toHaveBeenLastCalledWith(false);
    }

    for (const name of ['Community interests', 'Areas of expertise']) {
      const input = screen.getByLabelText(name);
      fireEvent.change(input, { target: { value: 'serverless' } });
      fireEvent.keyDown(input, { key: 'Enter' });
      expect(onDirtyChange).toHaveBeenLastCalledWith(true);
      fireEvent.click(screen.getByRole('button', { name: 'Remove tag serverless' }));
      expect(onDirtyChange).toHaveBeenLastCalledWith(false);
    }
  });

  it('offers one-click legacy import, updates public switch + visibility toggles, and persists via PATCH', async () => {
    let savedPayload: Record<string, unknown> | null = null;
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
      const method = (init?.method || 'GET').toUpperCase();
      if (url.endsWith('/api/v1/me/member-profile') && method === 'GET') {
        return jsonResponse(INITIAL_SETTINGS);
      }
      if (url.endsWith('/api/v1/me/member-profile') && method === 'PATCH') {
        savedPayload = JSON.parse(String(init?.body || '{}')) as Record<string, unknown>;
        return jsonResponse({
          ...INITIAL_SETTINGS,
          public_profile_enabled: true,
          member_bio: 'Speaker default bio',
          interest_tags: ['aws-lambda'],
          expertise_tags: ['aws-cdk'],
          visibility: {
            ...INITIAL_SETTINGS.visibility,
            show_links: false,
          },
        });
      }
      return jsonResponse({}, 404);
    });

    render(
      <MemoryRouter>
        <MemberProfileSettingsSection
          user={TEST_USER}
          tagSuggestions={[{ slug: 'aws-lambda', label: 'aws-lambda' }]}
        />
      </MemoryRouter>,
    );

    const importBtn = await screen.findByRole('button', {
      name: /Import from Speaker Profile & Account/i,
    });
    fireEvent.click(importBtn);

    const bioInput = screen.getByLabelText(/Member bio/i) as HTMLTextAreaElement;
    expect(bioInput.value).toBe('Speaker default bio');

    const publicSwitch = screen.getByRole('switch', {
      name: /Make my community profile public/i,
    });
    fireEvent.click(publicSwitch);

    const linksSwitch = screen.getByRole('switch', {
      name: /Public developer links/i,
    });
    fireEvent.click(linksSwitch);

    fireEvent.click(screen.getByRole('button', { name: /Save community profile/i }));

    await waitFor(() => {
      expect(savedPayload).not.toBeNull();
    });
    expect(savedPayload).toMatchObject({
      public_profile_enabled: true,
      member_bio: 'Speaker default bio',
      interest_tags: ['aws-lambda'],
      expertise_tags: ['aws-cdk'],
      visibility: {
        show_links: false,
      },
    });
    expect(
      await screen.findByText(/Community profile settings saved and published/i),
    ).toBeInTheDocument();
    expect(fetchSpy).toHaveBeenCalled();
  });

  describe('community leaderboard opt-in (AC 37, AC 51)', () => {
    const LEADERBOARD_SWITCH = 'Show me on the community leaderboard';

    it('is hidden when leaderboard_available is false', async () => {
      settingsFetch(INITIAL_SETTINGS, () => INITIAL_SETTINGS);
      render(<MemoryRouter><MemberProfileSettingsSection user={TEST_USER} /></MemoryRouter>);
      await waitFor(() => expect(screen.getByRole('button', { name: 'Save community profile' })).toBeEnabled());
      expect(screen.queryByRole('switch', { name: LEADERBOARD_SWITCH })).not.toBeInTheDocument();
    });

    it('defaults to off and is saved with the public profile in one PATCH', async () => {
      const patches: Record<string, unknown>[] = [];
      const available = { ...INITIAL_SETTINGS, leaderboard_available: true };
      settingsFetch(available, (body) => {
        patches.push(body);
        return { ...available, public_profile_enabled: true, leaderboard_opt_in: true };
      });
      render(<MemoryRouter><MemberProfileSettingsSection user={TEST_USER} /></MemoryRouter>);
      await waitFor(() => expect(screen.getByRole('button', { name: 'Save community profile' })).toBeEnabled());

      const optIn = screen.getByRole('switch', { name: LEADERBOARD_SWITCH });
      expect(optIn).not.toBeChecked();
      expect(optIn).toBeDisabled();
      expect(optIn).toHaveAccessibleDescription(/Hidden while your profile is private/);
      expect(optIn).toHaveAccessibleDescription(/event titles, topic titles and activity types/);

      fireEvent.click(screen.getByRole('switch', { name: 'Make my community profile public' }));
      expect(optIn).toBeEnabled();
      expect(screen.queryByText('Hidden while your profile is private')).not.toBeInTheDocument();
      fireEvent.click(optIn);
      fireEvent.click(screen.getByRole('button', { name: 'Save community profile' }));

      await waitFor(() => expect(patches).toHaveLength(1));
      expect(patches[0]).toMatchObject({ public_profile_enabled: true, leaderboard_opt_in: true });
      await waitFor(() => expect(optIn).toBeChecked());
    });

    it('shows the stored choice, disabled, while the profile is private and never sends it', async () => {
      const patches: Record<string, unknown>[] = [];
      const stored = {
        ...INITIAL_SETTINGS,
        public_profile_enabled: true,
        leaderboard_available: true,
        leaderboard_opt_in: true,
      };
      settingsFetch(stored, (body) => {
        patches.push(body);
        return { ...stored, public_profile_enabled: false };
      });
      render(<MemoryRouter><MemberProfileSettingsSection user={TEST_USER} /></MemoryRouter>);
      await waitFor(() => expect(screen.getByRole('button', { name: 'Save community profile' })).toBeEnabled());
      const optIn = screen.getByRole('switch', { name: LEADERBOARD_SWITCH });
      expect(optIn).toBeChecked();
      expect(optIn).toBeEnabled();

      fireEvent.click(screen.getByRole('switch', { name: 'Make my community profile public' }));
      expect(optIn).toBeChecked();
      expect(optIn).toBeDisabled();
      expect(screen.getByText('Hidden while your profile is private')).toBeInTheDocument();
      fireEvent.click(screen.getByRole('button', { name: 'Save community profile' }));

      await waitFor(() => expect(patches).toHaveLength(1));
      expect(patches[0]).not.toHaveProperty('leaderboard_opt_in');
      expect(patches[0]).toMatchObject({ public_profile_enabled: false });
      await screen.findByText(/profile remains private/i);
      expect(optIn).toBeChecked();
      expect(optIn).toBeDisabled();
    });

    it('sends an opt-out while the profile is public', async () => {
      const patches: Record<string, unknown>[] = [];
      const stored = {
        ...INITIAL_SETTINGS,
        public_profile_enabled: true,
        leaderboard_available: true,
        leaderboard_opt_in: true,
      };
      settingsFetch(stored, (body) => {
        patches.push(body);
        return { ...stored, leaderboard_opt_in: false };
      });
      const onDirtyChange = vi.fn();
      render(
        <MemoryRouter>
          <MemberProfileSettingsSection user={TEST_USER} onDirtyChange={onDirtyChange} />
        </MemoryRouter>,
      );
      await waitFor(() => expect(screen.getByRole('button', { name: 'Save community profile' })).toBeEnabled());
      const optIn = screen.getByRole('switch', { name: LEADERBOARD_SWITCH });
      fireEvent.click(optIn);
      expect(onDirtyChange).toHaveBeenLastCalledWith(true);
      fireEvent.click(screen.getByRole('button', { name: 'Save community profile' }));
      await waitFor(() => expect(patches).toHaveLength(1));
      expect(patches[0]).toMatchObject({ leaderboard_opt_in: false });
      await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false));
    });
  });
});
