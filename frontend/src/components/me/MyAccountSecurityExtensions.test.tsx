import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAuth } from '../../context/AuthContext';
import {
  ApiError,
  beginPasskeyRegistration,
  exportMyPersonalData,
  finishPasskeyRegistration,
  listMyPasskeys,
  listMySessions,
  verifyPasswordStepUp,
} from '../../lib/api';
import { MyAccountSecurityExtensions } from './MyAccountSecurityExtensions';

vi.mock('../../context/AuthContext', () => ({ useAuth: vi.fn() }));

vi.mock('../../lib/api', async (importOriginal) => ({
  ...await importOriginal<typeof import('../../lib/api')>(),
  beginPasskeyRegistration: vi.fn(),
  exportMyPersonalData: vi.fn(),
  finishPasskeyRegistration: vi.fn(),
  listMyPasskeys: vi.fn(),
  listMySessions: vi.fn(),
  verifyPasswordStepUp: vi.fn(),
}));

const securityPath = '/me/profile/security';
const timestamp = '2026-11-29T11:00:00Z';
const nicknameLabel = /Device nickname/;
const exportPasswordLabel = /Confirm current password/;

function setAccount(hasPassword: boolean) {
  vi.mocked(useAuth).mockReturnValue({
    user: { has_password: hasPassword },
    googleOAuthEnabled: true,
  } as ReturnType<typeof useAuth>);
}

function stepUpRequired(action: 'passkey_register' | 'data_export', method = 'password') {
  return new ApiError({
    code: 'step_up_required',
    status: 403,
    description: 'Step-up required',
    errors: { action, allowed_methods: [method] },
  });
}

function renderSecurity(hash = '') {
  render(
    <MemoryRouter initialEntries={[securityPath + hash]}>
      <MyAccountSecurityExtensions />
    </MemoryRouter>,
  );
}

async function confirmPasswordStepUp(action: 'passkey_register' | 'data_export') {
  const dialog = within(await screen.findByRole('dialog', { name: 'Verify your identity' }));
  fireEvent.change(dialog.getByLabelText(/^Current password/), { target: { value: 'step-up-password' } });
  fireEvent.click(dialog.getByRole('button', { name: 'Confirm password' }));
  await waitFor(() => expect(verifyPasswordStepUp).toHaveBeenCalledWith({
    action,
    resource_scope: null,
    current_password: 'step-up-password',
  }));
}

beforeEach(() => {
  setAccount(true);
  vi.stubGlobal('PublicKeyCredential', {
    isUserVerifyingPlatformAuthenticatorAvailable: async () => true,
  });
  vi.mocked(listMySessions).mockResolvedValue({ data: [], sliding_renewal_threshold_seconds: 60 });
  vi.mocked(listMyPasskeys).mockResolvedValue({ data: [], rp_id: 'example.test', user_id_b64url: '' });
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('MyAccountSecurityExtensions', () => {
  it('keeps session metadata and the revoke action in one line per session', async () => {
    const session = {
      id: 'current',
      device_label: 'Work laptop',
      auth_method: 'passkey',
      created_at: timestamp,
      last_seen_at: timestamp,
      expires_at: timestamp,
      max_expires_at: timestamp,
      is_current: true,
      can_renew: false,
    };
    vi.mocked(listMySessions).mockResolvedValue({
      data: [session, { ...session, id: 'other', device_label: null, is_current: false }],
      sliding_renewal_threshold_seconds: 60,
    });
    renderSecurity();

    const sessions = within(await screen.findByRole('list', { name: 'Active sessions' }));
    const [current, other] = sessions.getAllByRole('listitem');
    expect(current).toHaveClass('flex', 'items-center');
    expect(within(current).getByText('This device')).toBeInTheDocument();
    const metadata = within(other).getByText(/passkey · Last seen .* · Expires/);
    expect(metadata.parentElement).toHaveClass('truncate');
    expect(metadata.parentElement).toHaveAttribute('title', expect.stringContaining('Browser session'));
    const revoke = within(other).getByRole('button', { name: 'Revoke' });
    expect(revoke).toHaveClass('shrink-0');
    fireEvent.click(revoke);
    expect(await screen.findByRole('dialog', { name: 'Revoke device session' })).toBeInTheDocument();
  });

  it('opens the passkey editor with focus and keeps the nickname when collapsed', async () => {
    renderSecurity();
    const trigger = await screen.findByRole('button', { name: 'Add passkey' });
    expect(screen.getByLabelText(nicknameLabel)).not.toBeVisible();
    expect(trigger).toHaveAttribute('aria-expanded', 'false');

    fireEvent.click(trigger);
    const nickname = screen.getByRole('textbox', { name: nicknameLabel });
    expect(nickname).toHaveFocus();
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(beginPasskeyRegistration).not.toHaveBeenCalled();

    fireEvent.change(nickname, { target: { value: 'Work laptop' } });
    fireEvent.click(trigger);
    expect(trigger).toHaveFocus();
    expect(nickname).not.toBeVisible();
    fireEvent.click(trigger);
    expect(nickname).toHaveFocus();
    expect(nickname).toHaveValue('Work laptop');
  });

  it('starts the export form with focus on the password and retains errors and input on collapse', async () => {
    vi.mocked(exportMyPersonalData).mockRejectedValue(new ApiError({
      code: 'invalid_credentials',
      status: 400,
      description: 'Incorrect password',
    }));
    renderSecurity();
    const trigger = screen.getByRole('button', { name: 'Download my data' });
    expect(screen.getByLabelText(exportPasswordLabel)).not.toBeVisible();

    fireEvent.click(trigger);
    const password = screen.getByLabelText(exportPasswordLabel);
    expect(password).toHaveFocus();
    expect(exportMyPersonalData).not.toHaveBeenCalled();

    fireEvent.change(password, { target: { value: 'wrong-password' } });
    fireEvent.click(screen.getByRole('button', { name: 'Download JSON export' }));
    expect(await screen.findByRole('alert')).toBeVisible();
    expect(exportMyPersonalData).toHaveBeenCalledWith({ current_password: 'wrong-password' });

    fireEvent.click(trigger);
    expect(trigger).toHaveFocus();
    expect(password).not.toBeVisible();
    fireEvent.click(trigger);
    expect(password).toHaveFocus();
    expect(password).toHaveValue('wrong-password');
    expect(screen.getByRole('alert')).toBeVisible();
  });

  it.each([
    ['#passkey-nickname-input', nicknameLabel],
    ['#data-export-password', exportPasswordLabel],
  ])('reveals and focuses the field linked by %s', async (hash, label) => {
    renderSecurity(hash);
    const field = await screen.findByLabelText(label);
    await waitFor(() => expect(field).toHaveFocus());
    expect(field).toBeVisible();
  });

  it('keeps the nickname when passkey registration resumes after step-up', async () => {
    const credential = { id: 'credential-id' };
    const create = vi.fn().mockResolvedValue({ toJSON: () => credential });
    Object.defineProperty(navigator, 'credentials', { value: { create }, configurable: true });
    try {
      vi.mocked(beginPasskeyRegistration)
        .mockRejectedValueOnce(stepUpRequired('passkey_register'))
        .mockResolvedValueOnce({ challenge_id: 'challenge-id', options: {} });
      vi.mocked(verifyPasswordStepUp).mockResolvedValueOnce({
        proof_id: 'proof', action: 'passkey_register', method: 'password', expires_in: 60,
      });
      renderSecurity();
      fireEvent.click(await screen.findByRole('button', { name: 'Add passkey' }));
      fireEvent.change(screen.getByLabelText(nicknameLabel), { target: { value: 'Work laptop' } });
      fireEvent.click(screen.getByRole('button', { name: 'Create passkey' }));
      await confirmPasswordStepUp('passkey_register');

      await waitFor(() => expect(finishPasskeyRegistration).toHaveBeenCalledWith({
        challenge_id: 'challenge-id', nickname: 'Work laptop', credential,
      }));
      expect(beginPasskeyRegistration).toHaveBeenCalledTimes(2);
      expect(await screen.findByText('Passkey registered.')).toBeVisible();
    } finally {
      Reflect.deleteProperty(navigator, 'credentials');
    }
  });

  it('retries a password export after step-up without sending the original password again', async () => {
    vi.mocked(exportMyPersonalData)
      .mockRejectedValueOnce(stepUpRequired('data_export'))
      .mockRejectedValueOnce(new Error('Export failed. Try again.'));
    vi.mocked(verifyPasswordStepUp).mockResolvedValueOnce({
      proof_id: 'proof', action: 'data_export', method: 'password', expires_in: 60,
    });
    renderSecurity();
    fireEvent.click(screen.getByRole('button', { name: 'Download my data' }));
    fireEvent.change(screen.getByLabelText(exportPasswordLabel), { target: { value: 'original-password' } });
    fireEvent.click(screen.getByRole('button', { name: 'Download JSON export' }));
    await confirmPasswordStepUp('data_export');

    expect(exportMyPersonalData).toHaveBeenNthCalledWith(1, { current_password: 'original-password' });
    await waitFor(() => expect(exportMyPersonalData).toHaveBeenNthCalledWith(2, {}));
    expect(await screen.findByRole('alert')).toBeVisible();
    expect(screen.getByLabelText(exportPasswordLabel)).toBeVisible();
  });

  it('starts a passwordless export directly and offers step-up with Google', async () => {
    setAccount(false);
    vi.mocked(exportMyPersonalData).mockRejectedValueOnce(stepUpRequired('data_export', 'google_oauth'));
    renderSecurity();
    expect(screen.queryByLabelText(exportPasswordLabel)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Download my data' }));

    const dialog = within(await screen.findByRole('dialog', { name: 'Verify your identity' }));
    expect(dialog.getByRole('button', { name: 'Re-authenticate with Google' })).toBeVisible();
    expect(exportMyPersonalData).toHaveBeenCalledWith({});
  });
});
