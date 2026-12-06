import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AccountPage } from '../../pages/me/AccountPage';
import type { UserView } from '../../types/api';

function makeUser(): UserView {
  return {
    id: 'user-1',
    email: 'lan@example.com',
    name: 'Nguyễn Lan',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    avatar_version: '0',
    avatar: null,
    mfa_enabled: false,
    has_password: true,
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
    pending_email_change: null,
  };
}

const NEW_PASSWORD = 'NewStrongPass123!';

function renderAccount() {
  const passwordBodies: unknown[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    if (url === '/api/v1/me/password' && init?.method === 'POST') {
      passwordBodies.push(JSON.parse(String(init.body)));
      return new Response(JSON.stringify({ user: makeUser(), expires_in: 3600, csrf_token: 'csrf-next' }), { status: 200 });
    }
    if (url === '/api/v1/me') return new Response(JSON.stringify(makeUser()), { status: 200 });
    if (url === '/api/v1/me/security-methods') return Response.json({ has_password: true, google_oauth_enabled: false });
    return new Response('{}', { status: 404 });
  });
  render(
    <MemoryRouter initialEntries={['/me/profile/security']}>
      <AuthProvider>
        <AccountPage />
      </AuthProvider>
    </MemoryRouter>,
  );
  return { passwordBodies };
}

async function passwordForm(): Promise<HTMLFormElement> {
  fireEvent.click(await screen.findByRole('button', { name: 'Change password' }));
  const button = screen.getByRole('button', { name: 'Update password' });
  return button.closest('form') as HTMLFormElement;
}

describe('Change password form (UX-03)', () => {
  beforeEach(() => {
    setCsrfToken('csrf-account');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('has a Confirm new password field and refuses to send when the two passwords differ', async () => {
    const { passwordBodies } = renderAccount();
    const form = within(await passwordForm());
    expect(document.getElementById('security-methods')).toContainElement(form.getByRole('button', { name: 'Update password' }));
    fireEvent.change(form.getByLabelText(/^Current password/), { target: { value: 'OldPass123456!' } });
    fireEvent.change(form.getByLabelText(/^New password/), { target: { value: NEW_PASSWORD } });
    fireEvent.change(form.getByLabelText(/^Confirm new password/), { target: { value: 'NewStrongPass124!' } });
    fireEvent.click(form.getByRole('button', { name: 'Update password' }));

    expect(await form.findByText('The passwords do not match.')).toBeInTheDocument();
    expect(form.getByLabelText(/^Confirm new password/)).toHaveAttribute('aria-invalid', 'true');
    expect(passwordBodies).toHaveLength(0);
  });

  it('asks for the confirmation when it is empty', async () => {
    const { passwordBodies } = renderAccount();
    const form = within(await passwordForm());
    fireEvent.change(form.getByLabelText(/^Current password/), { target: { value: 'OldPass123456!' } });
    fireEvent.change(form.getByLabelText(/^New password/), { target: { value: NEW_PASSWORD } });
    fireEvent.click(form.getByRole('button', { name: 'Update password' }));

    expect(await form.findByText('Enter the new password again.')).toBeInTheDocument();
    expect(passwordBodies).toHaveLength(0);
  });

  it('sends the same API body as before when the passwords match, then clears all three fields', async () => {
    const { passwordBodies } = renderAccount();
    const form = within(await passwordForm());
    fireEvent.change(form.getByLabelText(/^Current password/), { target: { value: 'OldPass123456!' } });
    fireEvent.change(form.getByLabelText(/^New password/), { target: { value: NEW_PASSWORD } });
    fireEvent.change(form.getByLabelText(/^Confirm new password/), { target: { value: NEW_PASSWORD } });
    fireEvent.click(form.getByRole('button', { name: 'Update password' }));

    await waitFor(() =>
      expect(passwordBodies).toEqual([{ current_password: 'OldPass123456!', new_password: NEW_PASSWORD }]),
    );
    expect(await screen.findByText(/Password changed/)).toBeInTheDocument();
    for (const label of [/^Current password/, /^New password/, /^Confirm new password/]) {
      expect(form.getByLabelText(label)).toHaveValue('');
    }
  });

  it('offers a show/hide button for each of the three password fields', async () => {
    const user = userEvent.setup();
    renderAccount();
    const form = within(await passwordForm());
    const fields: Array<[RegExp, string]> = [
      [/^Current password/, 'Show current password'],
      [/^New password/, 'Show new password'],
      [/^Confirm new password/, 'Show confirm new password'],
    ];
    for (const [label, buttonName] of fields) {
      const input = form.getByLabelText(label);
      const toggle = form.getByRole('button', { name: buttonName });
      expect(input).toHaveAttribute('type', 'password');
      expect(toggle).toHaveAttribute('aria-pressed', 'false');
      expect(toggle).toHaveAttribute('aria-controls', input.id);
      expect(toggle).toHaveAttribute('type', 'button');

      await user.click(toggle);
      expect(input).toHaveAttribute('type', 'text');
      expect(toggle).toHaveAttribute('aria-pressed', 'true');

      await user.click(toggle);
      expect(input).toHaveAttribute('type', 'password');
      expect(toggle).toHaveAttribute('aria-pressed', 'false');
    }
  });

  it('showing a password does not submit the form', async () => {
    const user = userEvent.setup();
    const { passwordBodies } = renderAccount();
    const form = within(await passwordForm());
    await user.click(form.getByRole('button', { name: 'Show new password' }));
    expect(passwordBodies).toHaveLength(0);
    expect(form.queryByText('Enter your current password.')).toBeNull();
  });
});
