import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { appRoutes } from '../../routes';
import { resolveAccountLocation, safeReturnPath } from '../../lib/redirect';
import { resetThemeStoreForTests } from '../../lib/theme/themeStore';

const profile = '/me/profile';
const email = '/me/profile/notifications';
const security = '/me/profile/security';
const appearance = '/me/profile/appearance';
const legacy = '/settings/notifications';
const user = {
  id: 'user-1',
  name: 'Lan Nguyen',
  role: 'user',
  status: 'active',
  email: 'lan@example.com',
  email_verified: true,
  email_ownership: { status: 'proven' },
  has_password: true,
  avatar_version: '0',
  created_at: '2026-11-16T03:00:00Z',
};

function mockAccountApi({
  guest = false,
  failPrefs = false,
  failMethods = false,
  securityMethods,
}: {
  guest?: boolean;
  failPrefs?: boolean;
  failMethods?: boolean;
  securityMethods?: () => Promise<Response>;
} = {}) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = String(input);
    if (url === '/api/v1/me') return guest ? Response.json({}, { status: 401 }) : Response.json(user);
    if (url === '/api/v1/me/notification-preferences') {
      if (failPrefs) {
        failPrefs = false;
        return Response.json({ error: 'service_unavailable' }, { status: 400 });
      }
      return Response.json({ data: [] });
    }
    if (url === '/api/v1/me/security-methods') {
      if (securityMethods) return securityMethods();
      if (failMethods) {
        failMethods = false;
        return Response.json({ error: 'service_unavailable' }, { status: 400 });
      }
      return Response.json({ has_password: true, google_oauth_enabled: false, google: null });
    }
    if (url === '/api/v1/me/email-ownership-policy') return Response.json({});
    if (url.startsWith('/api/v1/me/') || url.startsWith('/api/v1/notifications')) return Response.json({ data: [] });
    return Response.json({}, { status: 404 });
  });
}

function renderAt(path: string) {
  const router = createMemoryRouter(appRoutes, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
  return router;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('Account routes', () => {
  it.each([
    ['', email, '', 'Email & notifications'],
    ['#profile-details', profile, '#profile-details', 'Profile photo'],
    ['#email-settings', email, '#email-settings', 'Email'],
    ['#notifications', email, '#notifications', 'Notifications'],
    ['#security', security, '#security', 'Sign-in methods & connected accounts'],
    ['#email-change', email, '#email-change', 'Change email address'],
    ['#email-ownership', email, '#email-ownership', 'Email ownership'],
    ['#mfa-security', security, '#mfa-security', 'Two-factor authentication (2FA)'],
    ['#deactivate-account', security, '#deactivate-account', 'Permanently deactivate account'],
    ['#applicant-profile', profile, '#applicant-profile', 'Applicant profile'],
    ['#speaker-profile', profile, '#speaker-profile', 'Default speaker profile'],
  ])('opens the legacy account link %s and focuses its destination', async (entry, pathname, hash, heading) => {
    mockAccountApi();
    const router = renderAt(legacy + entry);
    await waitFor(() => expect(router.state.location).toMatchObject({ pathname, hash }));
    const account = within(screen.getByRole('main'));
    await waitFor(() => expect(account.getByRole('heading', { name: heading })).toHaveFocus());
  });

  it('focuses the editable LinkedIn field from its former speaker fragment', async () => {
    mockAccountApi();
    const router = renderAt(legacy + '#speaker-linkedin-url');
    const field = await screen.findByRole('textbox', { name: /LinkedIn URL/ });
    expect(field).toHaveFocus();
    expect(router.state.location).toMatchObject({ pathname: profile, hash: '#profile-linkedin' });
  });

  it('preserves the registration return URL and focuses Applicant profile', async () => {
    mockAccountApi();
    const search = '?incomplete=1&next=%2Fevents%2Fe1%3Fapply%3D1';
    const router = renderAt(legacy + search + '#profile-details');
    expect(await screen.findByRole('heading', { name: 'Applicant profile' })).toHaveFocus();
    expect(router.state.location).toMatchObject({ pathname: profile, search, hash: '#applicant-profile' });
  });

  it('carries a legacy fragment through sign-in using an allowed OAuth return path', async () => {
    mockAccountApi({ guest: true });
    const router = renderAt(legacy + '#mfa-security');
    await waitFor(() => expect(router.state.location.pathname).toBe('/login'));
    const from = (router.state.location.state as { from: string }).from;
    expect(safeReturnPath(from)).toBe(security + '?account_section=mfa-security');
    expect(resolveAccountLocation(security, '?account_section=mfa-security', '')).toEqual({
      pathname: security, search: '', hash: '#mfa-security',
    });
  });

  it.each([
    ['?oauth_status=linked', security, '', 'Google Sign-In has been linked'],
    ['?step_up=ready&action=email_change_request', email, '#email-change', 'Submit your email request again'],
    ['?step_up=ready&action=email_ownership_request', email, '#email-ownership', 'Submit your email request again'],
    ['?step_up=ready&action=totp_setup', security, '#mfa-security', 'Google re-authentication succeeded'],
  ])('opens %s on the matching tab and retains its feedback', async (query, pathname, hash, message) => {
    mockAccountApi();
    const router = renderAt(legacy + query);
    expect(await screen.findByText(new RegExp(message))).toBeInTheDocument();
    await waitFor(() => expect(router.state.location).toMatchObject({ pathname, search: '', hash }));
  });

  it('focuses sign-in methods from a security alert link', async () => {
    mockAccountApi();
    renderAt(security + '#security-methods');
    expect(await screen.findByRole('heading', { name: 'Sign-in methods & connected accounts' })).toHaveFocus();
  });

  it.each([
    ['email_change_request', '#email-change', 'Change email address'],
    ['email_ownership_request', '#email-ownership', 'Email ownership'],
  ])('restores the %s form and shows the wrong-account error there', async (action, hash, heading) => {
    const fetch = mockAccountApi();
    const router = renderAt(legacy + '?oauth_error=subject_mismatch&action=' + action);
    const formHeading = await screen.findByRole('heading', { name: heading });
    expect(formHeading).toHaveFocus();
    const form = within(document.getElementById(hash.slice(1))!);
    expect(form.getByRole('alert')).toHaveTextContent(/different Google account/);
    await waitFor(() => expect(router.state.location).toMatchObject({ pathname: email, search: '', hash }));
    expect(fetch.mock.calls.every(([, init]) => !init?.method || init.method === 'GET')).toBe(true);
  });

  it.each([
    [true, 'current-password', 'current-password'],
    [false, 'set-initial-password', 'set-initial-password'],
    [false, 'current-password', 'security-methods'],
  ])('focuses a legacy password destination after a delayed response (password: %s, fragment: %s)', async (hasPassword, fragment, destination) => {
    let respond!: (response: Response) => void;
    const pending = new Promise<Response>((resolve) => { respond = resolve; });
    mockAccountApi({ securityMethods: () => pending });
    const router = renderAt(legacy + '#' + fragment);
    await screen.findByRole('heading', { name: 'Security', level: 1 });
    expect(document.getElementById(fragment)).toBeNull();
    respond(Response.json({ has_password: hasPassword, google_oauth_enabled: false, google: null }));
    await waitFor(() => {
      const target = document.getElementById(destination);
      expect(destination === 'security-methods' ? target?.querySelector('h2') : target).toHaveFocus();
    });
    expect(router.state.location).toMatchObject({ pathname: security, hash: '#' + fragment });
  });

  it('opens a collapsed password form, focuses its first field, and preserves its draft on collapse', async () => {
    mockAccountApi();
    renderAt(security);
    const trigger = await screen.findByRole('button', { name: 'Change password' });
    const methods = within(trigger.closest('#security-methods')!);
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(methods.queryByRole('button', { name: 'Update password' })).not.toBeInTheDocument();

    fireEvent.click(trigger);
    const current = methods.getByLabelText(/^Current password/);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(current).toHaveFocus();
    fireEvent.change(current, { target: { value: 'Draft password' } });
    fireEvent.click(trigger);
    expect(trigger).toHaveFocus();
    expect(current).not.toBeVisible();

    fireEvent.click(trigger);
    expect(current).toHaveFocus();
    expect(current).toHaveValue('Draft password');
  });

  it('opens the speaker profile editor independently of its heading anchor', async () => {
    mockAccountApi();
    renderAt(profile + '#speaker-profile');
    const heading = await screen.findByRole('heading', { name: 'Default speaker profile' });
    expect(heading).toHaveFocus();
    expect(screen.queryByRole('textbox', { name: 'Headline' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Edit speaker profile' }));
    expect(screen.getByRole('textbox', { name: 'Headline' })).toHaveFocus();
  });

  it('opens the speaker editor for a direct link to its bio field', async () => {
    mockAccountApi();
    renderAt(profile + '#speaker-default-bio');
    const bio = await screen.findByRole('textbox', { name: 'Default speaker bio' });
    expect(bio).toHaveFocus();
  });

  it('asks before discarding a password draft on tab navigation', async () => {
    mockAccountApi();
    const router = renderAt(security);
    const trigger = await screen.findByRole('button', { name: 'Change password' });
    fireEvent.click(trigger);
    const methods = within(trigger.closest('#security-methods')!);
    const current = methods.getByLabelText(/^Current password/);
    const replacement = methods.getByLabelText(/^New password/);
    fireEvent.change(current, { target: { value: 'Secret current password' } });
    fireEvent.change(replacement, { target: { value: 'Secret updated password' } });
    const navigation = within(screen.getByRole('navigation', { name: 'Account settings' }));
    const profileLink = navigation.getByRole('link', { name: 'Profile' });
    fireEvent.click(trigger);
    expect(current).not.toBeVisible();
    fireEvent.click(profileLink);
    expect(await screen.findByRole('dialog', { name: 'Leave without saving?' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Stay on page' }));
    expect(current).toHaveValue('Secret current password');
    expect(replacement).toHaveValue('Secret updated password');

    fireEvent.click(profileLink);
    fireEvent.click(await screen.findByRole('button', { name: 'Leave page' }));
    await waitFor(() => expect(router.state.location.pathname).toBe(profile));
    fireEvent.click(navigation.getByRole('link', { name: 'Security' }));
    const reopened = within((await screen.findByRole('heading', { name: 'Change password' })).closest('#security-methods')!);
    expect(reopened.getByLabelText(/^Current password/)).toHaveValue('');
    expect(reopened.getByLabelText(/^New password/)).toHaveValue('');
  });

  it('does not move focus to the heading on the initial load without a fragment', async () => {
    mockAccountApi();
    renderAt(profile);
    const heading = await screen.findByRole('heading', { level: 1, name: 'Profile' });
    await screen.findByRole('heading', { name: 'Profile photo' });
    expect(heading).not.toHaveFocus();
    expect(heading).toHaveAttribute('tabindex', '-1');
    expect(heading).toHaveClass('outline-hidden', 'focus-visible:shadow-focus');
  });

  it('uses real navigation with the current link and focuses each tab heading', async () => {
    mockAccountApi();
    const router = renderAt(profile);
    const navigation = within(await screen.findByRole('navigation', { name: 'Account settings' }));
    for (const [name, path] of [['Email & notifications', email], ['Profile', profile], ['Security', security]]) {
      const link = navigation.getByRole('link', { name });
      expect(link).toHaveAttribute('href', path);
      fireEvent.click(link);
      await waitFor(() => expect(router.state.location.pathname).toBe(path));
      const heading = await screen.findByRole('heading', { level: 1, name });
      expect(heading).toHaveFocus();
      expect(link).toHaveAttribute('aria-current', 'page');
      expect(navigation.getAllByRole('link', { current: 'page' })).toHaveLength(1);
    }
    expect(screen.getByRole('heading', { name: 'Active sessions & devices' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Signed-in devices' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Sign out all devices' })).toBeInTheDocument();
  });
});

describe('Account settings initial requests', () => {
  it('shows retry for notification load failure and an empty message only after success', async () => {
    const fetch = mockAccountApi({ failPrefs: true });
    renderAt(legacy);
    const block = within((await screen.findByRole('heading', { name: 'Notifications' })).closest('section')!);
    expect(await block.findByText("Couldn't load notification settings")).toBeInTheDocument();
    expect(block.queryByText('No notification preferences are available.')).not.toBeInTheDocument();
    fireEvent.click(block.getByRole('button', { name: 'Try again' }));
    expect(await block.findByText('No notification preferences are available.')).toBeInTheDocument();
    expect(fetch.mock.calls.filter(([url]) => url === '/api/v1/me/notification-preferences')).toHaveLength(2);
  });

  it('shows retry for sign-in methods failure and disabled Google only after success', async () => {
    const fetch = mockAccountApi({ failMethods: true });
    renderAt(legacy + '#security');
    expect(await screen.findByText("Couldn't load sign-in methods")).toBeInTheDocument();
    const block = within(document.getElementById('security-methods')!);
    expect(block.queryByText(/Google Sign-In is disabled/)).not.toBeInTheDocument();
    expect(block.queryByText('Passwordless account')).not.toBeInTheDocument();
    fireEvent.click(block.getByRole('button', { name: 'Try again' }));
    expect(await block.findByText(/Google Sign-In is disabled/)).toBeInTheDocument();
    expect(block.getByRole('heading', { name: 'Change password' })).toBeInTheDocument();
    expect(fetch.mock.calls.filter(([url]) => url === '/api/v1/me/security-methods')).toHaveLength(2);
  });
});

describe('Account settings Appearance tab', () => {
  const root = document.documentElement;

  afterEach(() => {
    resetThemeStoreForTests();
    root.removeAttribute('data-ink-theme');
    root.removeAttribute('data-theme');
    window.localStorage.clear();
  });

  it('chooses the theme in this browser from the Appearance tab', async () => {
    resetThemeStoreForTests();
    root.setAttribute('data-ink-theme', 'enabled');
    mockAccountApi();
    renderAt(appearance);
    expect(await screen.findByRole('heading', { level: 1, name: 'Appearance' })).toBeInTheDocument();
    const navigation = within(screen.getByRole('navigation', { name: 'Account settings' }));
    expect(navigation.getByRole('link', { name: 'Appearance' })).toHaveAttribute('aria-current', 'page');
    expect(navigation.getAllByRole('link').map((link) => link.textContent)).toEqual([
      'Profile', 'Email & notifications', 'Security', 'Appearance',
    ]);

    const selector = screen.getByRole('radiogroup', { name: 'Theme' });
    expect(selector).toHaveAccessibleDescription('Saved in this browser. System follows your device setting.');
    expect(within(selector).getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
    fireEvent.click(within(selector).getByRole('radio', { name: 'Ink' }));
    expect(within(selector).getByRole('radio', { name: 'Ink' })).toHaveAttribute('aria-checked', 'true');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
    expect(root.getAttribute('data-theme')).toBe('ink');
  });

  it('maps the #appearance fragment and the legacy link to the Appearance tab', () => {
    expect(resolveAccountLocation('/settings/notifications', '', '#appearance')).toEqual({
      pathname: appearance, search: '', hash: '#appearance',
    });
  });

  it('hides the tab and falls back to Profile when Ink is disabled', async () => {
    resetThemeStoreForTests();
    root.setAttribute('data-ink-theme', 'disabled');
    mockAccountApi();
    renderAt(appearance);
    expect(await screen.findByRole('heading', { level: 1, name: 'Profile' })).toBeInTheDocument();
    const navigation = within(screen.getByRole('navigation', { name: 'Account settings' }));
    expect(navigation.queryByRole('link', { name: 'Appearance' })).not.toBeInTheDocument();
    expect(screen.queryByRole('radiogroup', { name: 'Theme' })).not.toBeInTheDocument();
  });
});
