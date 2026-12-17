import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { profileRedirectPath } from '../../lib/profile';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AccountPage } from '../../pages/me/AccountPage';
import type { UserView } from '../../types/api';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan.nguyen@example.com',
    name: 'Lan Nguyen',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-16T03:00:00Z',
    email_ownership: { status: 'unproven', verified_at: null },
    verification: { status: 'verified', method: 'admin_manual', verified_at: '2026-11-16T04:00:00Z' },
    avatar_version: '0',
    avatar: null,
    pending_email_change: null,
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

function completeUser() {
  const user = makeUser();
  return makeUser({ profile: {
    ...user.profile,
    occupation_status: 'student',
    school_name: 'Danang University',
    cloud_experience_band: 'lt_1',
    linkedin_url: 'https://www.linkedin.com/in/old',
    facebook_url: 'https://www.facebook.com/lan',
    complete: true,
  } });
}

function attemptUnload() {
  return window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
}

const SLOW = { timeout: 15000 };
let patchBody: Record<string, unknown> | null = null;

function mockApi(initial: UserView, { publicProfile = false, rejectLinkedIn = false, rejectName = false, rejectSpeaker = false } = {}) {
  let current = initial;
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    if (url === '/api/v1/me' && init?.method === 'PATCH') {
      const patch = JSON.parse(String(init.body));
      patchBody = patch;
      if ((rejectName && patch.name) || (rejectSpeaker && patch.default_speaker_bio)) {
        return Response.json({ error: 'forbidden' }, { status: 403 });
      }
      if (rejectLinkedIn && patch.linkedin_url) {
        return Response.json({
          error: 'validation_failed',
          errors: { linkedin_url: [{ code: 'https_required', message: '', params: {} }] },
        }, { status: 422 });
      }
      const profile = { ...current.profile };
      for (const field of Object.keys(current.profile) as (keyof UserView['profile'])[]) {
        if (Object.hasOwn(patch, field)) Object.assign(profile, { [field]: patch[field] });
      }
      if (patch.linkedin_url) profile.linkedin_url = patch.linkedin_url.replace(/\/$/, '');
      current = {
        ...current,
        ...patch,
        profile,
        linkedin_url: profile.linkedin_url,
      };
      return Response.json(current);
    }
    if (url === '/api/v1/me') return Response.json(current);
    if (url === '/api/v1/me/member-profile') {
      return Response.json({
        public_profile_enabled: false,
        member_bio: init?.method === 'PATCH' ? JSON.parse(String(init.body)).member_bio : 'Saved community bio',
      });
    }
    if (publicProfile && url === '/api/v1/speakers/' + current.id) return Response.json({ id: current.id });
    if (url.startsWith('/api/v1/me/registrations')) return new Response(JSON.stringify({ data: [], page: 1, page_size: 100, total: 0, total_pages: 0 }), { status: 200 });
    if (url === '/api/v1/me/notification-preferences') return new Response(JSON.stringify({ data: [] }), { status: 200 });
    return new Response('{}', { status: 404 });
  });
}

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AuthProvider>
        <AccountPage />
      </AuthProvider>
    </MemoryRouter>,
  );
}

vi.setConfig({ testTimeout: 30000 });

describe('applicant profile lives in the account settings page', () => {
  beforeEach(() => {
    patchBody = null;
    clearCsrfToken();
    setCsrfToken('csrf-profile');
  });
  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('shows the required fields with Facebook and LinkedIn icons inside Profile details', async () => {
    mockApi(makeUser());
    renderAt('/me/profile');
    await screen.findByRole('heading', { name: 'Applicant profile' }, SLOW);
    const profile = within(document.getElementById('applicant-profile') as HTMLElement);
    const linkedin = profile.getByLabelText(/LinkedIn URL/i);
    const facebook = profile.getByLabelText(/Facebook URL/i);
    expect(linkedin).toBeRequired();
    expect(linkedin).toHaveAccessibleDescription(/approved talk at a published or completed event/);
    expect(screen.queryByRole('link', { name: 'View my public profile' })).not.toBeInTheDocument();
    expect(facebook).toBeRequired();
    expect(linkedin.closest('[data-slot="field"]')?.querySelector('svg')).not.toBeNull();
    expect(facebook.closest('[data-slot="field"]')?.querySelector('svg')).not.toBeNull();
    expect(profile.getByLabelText(/Current status/i)).toBeInTheDocument();
    expect(profile.getByLabelText(/Cloud experience/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/Full name/i)).toBeInTheDocument();
  });

  it('keeps the LinkedIn field empty when the current profile has cleared it', async () => {
    mockApi(makeUser({ linkedin_url: 'https://www.linkedin.com/in/old' }));
    renderAt('/me/profile');
    const profile = within(await screen.findByRole('region', { name: 'Applicant profile' }));
    expect(profile.getByLabelText(/LinkedIn URL/i)).toHaveValue('');
    expect(screen.queryByText('https://www.linkedin.com/in/old')).toBeNull();
  });

  it('rejects invalid profile links and saves a complete profile from the same page', async () => {
    mockApi(makeUser());
    renderAt('/me/profile');
    await screen.findByRole('heading', { name: 'Applicant profile' }, SLOW);
    const profile = within(document.getElementById('applicant-profile') as HTMLElement);
    fireEvent.change(profile.getByLabelText(/Current status/i), { target: { value: 'student' } });
    fireEvent.change(profile.getByLabelText(/^School/i), { target: { value: 'Danang University' } });
    fireEvent.change(profile.getByLabelText(/Cloud experience/i), { target: { value: 'lt_1' } });
    const linkedin = profile.getByLabelText(/LinkedIn URL/i);
    fireEvent.change(linkedin, { target: { value: 'https://n/a' } });
    fireEvent.blur(linkedin);
    expect(linkedin).toHaveAttribute('aria-invalid', 'true');
    expect(linkedin).toHaveAccessibleDescription(/personal LinkedIn URL/);
    fireEvent.change(profile.getByLabelText(/Facebook URL/i), { target: { value: 'https://www.facebook.com/lan' } });
    fireEvent.click(profile.getByRole('button', { name: /save applicant profile/i }));
    expect(await profile.findByText(/enter a personal LinkedIn URL/i)).toBeInTheDocument();
    expect(patchBody).toBeNull();
    expect(linkedin).toHaveFocus();
    expect(linkedin).toHaveValue('https://n/a');
    expect(profile.getByLabelText(/^School/i)).toHaveValue('Danang University');

    fireEvent.change(profile.getByLabelText(/LinkedIn URL/i), { target: { value: 'https://www.linkedin.com/in/lan' } });
    expect(profile.queryByText(/enter a personal LinkedIn URL/i)).not.toBeInTheDocument();
    fireEvent.click(profile.getByRole('button', { name: /save applicant profile/i }));
    await waitFor(() => expect(patchBody).not.toBeNull());
    expect(patchBody).toMatchObject({
      occupation_status: 'student',
      school_name: 'Danang University',
      cloud_experience_band: 'lt_1',
      linkedin_url: 'https://www.linkedin.com/in/lan',
      facebook_url: 'https://www.facebook.com/lan',
    });
    expect(await profile.findByText(/Profile saved/i)).toBeInTheDocument();
  });

  it('links to the public speaker page when its API confirms that it exists', async () => {
    mockApi(completeUser(), { publicProfile: true });
    renderAt('/me/profile');

    expect(await screen.findByRole('link', { name: 'View my public profile' }))
      .toHaveAttribute('href', '/speakers/user-1');
  });

  it('shares the normalized LinkedIn URL while keeping an unsaved bio and saving only speaker fields', async () => {
    mockApi(completeUser());
    renderAt('/me/profile');
    const linkedin = await screen.findByLabelText(/^LinkedIn URL/);
    fireEvent.click(await screen.findByRole('button', { name: 'Edit speaker profile' }));
    const bio = screen.getByLabelText('Default speaker bio');
    expect(screen.getAllByLabelText(/^LinkedIn URL/)).toHaveLength(1);
    expect(attemptUnload()).toBe(true);
    fireEvent.change(linkedin, { target: { value: 'https://www.linkedin.com/in/new/' } });
    fireEvent.change(bio, { target: { value: 'This bio is still a draft.' } });
    expect(attemptUnload()).toBe(false);
    fireEvent.click(screen.getByRole('link', { name: 'Edit LinkedIn URL' }));
    expect(linkedin).toHaveFocus();

    expect(screen.getByText('Unsaved applicant profile changes')).toBeInTheDocument();
    expect(screen.getByText('Unsaved speaker profile changes')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Save applicant profile' }));
    expect(await screen.findByText('Applicant profile saved.')).toBeInTheDocument();
    expect(screen.queryByText('Unsaved applicant profile changes')).not.toBeInTheDocument();
    expect(screen.getByText('Unsaved speaker profile changes')).toBeInTheDocument();
    expect(linkedin).toHaveValue('https://www.linkedin.com/in/new');
    expect(screen.getByText('https://www.linkedin.com/in/new')).toBeInTheDocument();
    expect(bio).toHaveValue('This bio is still a draft.');
    expect(attemptUnload()).toBe(false);
    expect(patchBody).not.toHaveProperty('default_speaker_bio');

    fireEvent.click(screen.getByRole('button', { name: 'Save speaker profile' }));
    expect(await screen.findByText('Speaker profile updated.')).toBeInTheDocument();
    expect(patchBody).toHaveProperty('default_speaker_bio', 'This bio is still a draft.');
    expect(patchBody).not.toHaveProperty('linkedin_url');
    expect(linkedin).toHaveValue('https://www.linkedin.com/in/new');
    await waitFor(() => expect(attemptUnload()).toBe(true));
    fireEvent.change(bio, { target: { value: 'This bio is still a draft.  ' } });
    expect(attemptUnload()).toBe(true);
  });

  it('saves only the display name and keeps the applicant draft until it is saved separately', async () => {
    mockApi(completeUser());
    renderAt('/me/profile');
    const display = within(await screen.findByRole('form', { name: 'Display name' }));
    const applicant = within(screen.getByRole('region', { name: 'Applicant profile' }));
    const linkedin = applicant.getByLabelText(/^LinkedIn URL/);
    fireEvent.change(display.getByRole('textbox', { name: 'Full name' }), { target: { value: 'Lan Builder' } });
    fireEvent.change(linkedin, { target: { value: 'https://www.linkedin.com/in/draft' } });
    expect(display.getByText('Unsaved display name')).toBeInTheDocument();
    expect(applicant.getByText('Unsaved applicant profile changes')).toBeInTheDocument();
    fireEvent.click(display.getByRole('button', { name: 'Save display name' }));
    expect(await display.findByText('Display name updated.')).toBeInTheDocument();
    expect(patchBody).toEqual({ name: 'Lan Builder' });
    expect(display.queryByText('Unsaved display name')).not.toBeInTheDocument();
    expect(linkedin).toHaveValue('https://www.linkedin.com/in/draft');
    expect(applicant.getByText('Unsaved applicant profile changes')).toBeInTheDocument();
    expect(attemptUnload()).toBe(false);
    fireEvent.click(applicant.getByRole('button', { name: 'Save applicant profile' }));
    expect(await applicant.findByText('Applicant profile saved.')).toBeInTheDocument();
    expect(patchBody).toMatchObject({ linkedin_url: 'https://www.linkedin.com/in/draft' });
    expect(patchBody).not.toHaveProperty('name');
    await waitFor(() => expect(attemptUnload()).toBe(true));
  });

  it.each([
    { section: 'Display name', field: 'Full name', value: 'Lan Builder', button: 'Save display name', rejectName: true },
    { section: 'Default speaker profile', field: 'Default speaker bio', value: 'My draft speaker bio', button: 'Save speaker profile', rejectSpeaker: true },
  ])('shows a failed save in the $section form and keeps its draft', async ({ section, field, value, button, ...options }) => {
    mockApi(completeUser(), options);
    renderAt('/me/profile');
    if (options.rejectSpeaker) fireEvent.click(await screen.findByRole('button', { name: 'Edit speaker profile' }));
    const form = within(await screen.findByRole('form', { name: section }));
    const input = form.getByRole('textbox', { name: field });
    fireEvent.change(input, { target: { value } });
    fireEvent.click(form.getByRole('button', { name: button }));
    expect(await form.findByRole('alert')).toHaveTextContent('You do not have permission to do this.');
    expect(input).toHaveValue(value);
    expect(attemptUnload()).toBe(false);
  });

  it('focuses an API-invalid applicant field and clears its error when corrected', async () => {
    mockApi(completeUser(), { rejectLinkedIn: true });
    renderAt('/me/profile');
    const linkedin = await screen.findByLabelText(/^LinkedIn URL/);
    fireEvent.click(screen.getByRole('button', { name: 'Save applicant profile' }));
    await waitFor(() => expect(linkedin).toHaveAccessibleDescription(/Links must use https:\/\/\./));
    expect(linkedin).toHaveFocus();
    fireEvent.change(linkedin, { target: { value: 'http://insecure.example' } });
    expect(linkedin).toHaveAttribute('aria-invalid', 'true');
    fireEvent.change(linkedin, { target: { value: 'https://www.linkedin.com/in/new' } });
    expect(linkedin).not.toHaveAttribute('aria-invalid', 'true');
  });

  it('opens and focuses the photo picker and offers focused shortcuts to the profile forms', async () => {
    mockApi(makeUser());
    renderAt('/me/profile');
    const changePhoto = await screen.findByRole('button', { name: 'Change photo' });
    const input = screen.getByLabelText('Choose photo');
    const openPicker = vi.spyOn(input, 'click');
    // The native picker is visually hidden but stays labelled; the button is the only visible control.
    expect(input).toHaveAttribute('type', 'file');
    expect(input).toHaveAttribute('tabindex', '-1');
    expect(input.parentElement).toHaveClass('sr-only');
    expect(changePhoto).toHaveAccessibleDescription(/JPEG, PNG, or WebP/);
    fireEvent.click(changePhoto);
    expect(openPicker).toHaveBeenCalledOnce();
    const headings = screen.getAllByRole('heading', { level: 2 }).map((heading) => heading.textContent);
    expect(headings).toEqual([
      'Profile photo',
      'Display name',
      'Technical interests',
      'Applicant profile',
      'Default speaker profile',
      'Community membership profile',
    ]);
    const shortcuts = within(screen.getByRole('navigation', { name: 'On this page' }));
    fireEvent.click(shortcuts.getByRole('link', { name: 'Speaker profile' }));
    expect(screen.getByRole('heading', { name: 'Default speaker profile' })).toHaveFocus();
    fireEvent.click(shortcuts.getByRole('link', { name: 'Applicant profile' }));
    expect(screen.getByRole('heading', { name: 'Applicant profile' })).toHaveFocus();
  });

  it('returns to the application after saving the required changes', async () => {
    mockApi(completeUser());
    const router = createMemoryRouter([
      { path: '/me/profile', element: <AuthProvider><AccountPage /></AuthProvider> },
      { path: '/events/e1', element: <h1>Application resumed</h1> },
    ], { initialEntries: [profileRedirectPath('/events/e1?apply=1')] });
    render(<RouterProvider router={router} />);
    const linkedin = await screen.findByLabelText(/^LinkedIn URL/);
    fireEvent.change(linkedin, { target: { value: 'https://www.linkedin.com/in/new/' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save applicant profile' }));
    expect(await screen.findByRole('heading', { name: 'Application resumed' })).toBeInTheDocument();
    expect(router.state.location).toMatchObject({ pathname: '/events/e1', search: '?apply=1' });
  });

  it.each(['save', 'discard'])('guards the return to the application until the member chooses to %s the community draft', async (action) => {
    const fetchSpy = mockApi(completeUser());
    const router = createMemoryRouter([
      { path: '/me/profile', element: <AuthProvider><AccountPage /></AuthProvider> },
      { path: '/events/e1', element: <h1>Application resumed</h1> },
    ], { initialEntries: [profileRedirectPath('/events/e1?apply=1')] });
    render(<RouterProvider router={router} />);
    const community = within(await screen.findByRole('region', { name: 'Community membership profile' }));
    const bio = community.getByLabelText('Member bio');
    await waitFor(() => expect(bio).toHaveValue('Saved community bio'));
    const draft = 'My community bio draft';
    const communityWrites = () => fetchSpy.mock.calls.filter(([path, init]) =>
      path === '/api/v1/me/member-profile' && init?.method === 'PATCH',
    );
    fireEvent.change(bio, { target: { value: draft } });
    expect(community.getByRole('status')).toHaveTextContent('Unsaved community profile changes');
    expect(attemptUnload()).toBe(false);
    fireEvent.change(screen.getByLabelText(/^LinkedIn URL/), { target: { value: 'https://www.linkedin.com/in/new' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save applicant profile' }));

    const dialog = within(await screen.findByRole('dialog', { name: 'Leave without saving?' }));
    expect(router.state.location.pathname).toBe('/me/profile');
    expect(patchBody).toMatchObject({ linkedin_url: 'https://www.linkedin.com/in/new' });
    expect(patchBody).not.toHaveProperty('member_bio');
    expect(communityWrites()).toHaveLength(0);
    if (action === 'save') {
      fireEvent.click(dialog.getByRole('button', { name: 'Stay on page' }));
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(await screen.findByText('Applicant profile saved.')).toBeInTheDocument();
      expect(bio).toHaveValue(draft);
      expect(attemptUnload()).toBe(false);
      fireEvent.click(community.getByRole('button', { name: 'Save community profile' }));
    } else {
      fireEvent.click(dialog.getByRole('button', { name: 'Leave page' }));
    }
    expect(await screen.findByRole('heading', { name: 'Application resumed' })).toBeInTheDocument();
    expect(router.state.location).toMatchObject({ pathname: '/events/e1', search: '?apply=1' });
    expect(communityWrites()).toHaveLength(action === 'save' ? 1 : 0);
  });

  it('shows the incomplete-profile notice and sends applicants to the account page', async () => {
    expect(profileRedirectPath('/events/e1')).toBe('/me/profile?incomplete=1&next=%2Fevents%2Fe1#applicant-profile');
    mockApi(makeUser());
    renderAt('/me/profile?incomplete=1&next=%2Fevents%2Fe1');
    await screen.findByRole('heading', { name: 'Applicant profile' }, SLOW);
    const profile = within(document.getElementById('applicant-profile') as HTMLElement);
    expect(profile.getByLabelText(/LinkedIn URL/i)).toBeInTheDocument();
    expect(profile.getByText(/Add or fix the required information before applying/i)).toBeInTheDocument();
  });
});
