import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import * as accountContext from '../../lib/accountContext';
import { resetAccountsApiForTests } from '../../lib/accountsApi';
import { clearCsrfToken } from '../../lib/csrf';
import { eventStreamManager } from '../../lib/eventStream';
import { readGoogleReauthTarget } from '../../lib/googleReauthTarget';
import * as oauthRedirect from '../../lib/oauthRedirect';
import type { StepUpAllowedMethod } from '../../lib/errors';
import {
  installBroadcastChannel,
  installFakeBrowser,
  makeUser,
  memberId,
  memberView,
  type FakeBrowser,
  type FakeMember,
} from '../../test/multiAccountServer';
import { VerifyAccountDialog } from '../auth/VerifyAccountDialog';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com');
const memberA: FakeMember = { id: memberId(1), user: userA };
const staffB: FakeMember = { id: memberId(2), user: userB, state: 'reauth_required', reason: 'privileged', privileged: true };

let broadcast: ReturnType<typeof installBroadcastChannel>;
let credentialsGet: ReturnType<typeof vi.fn>;

function renderDialog(member: FakeMember, allowedMethods: StepUpAllowedMethod[] | null) {
  return render(
    <MemoryRouter>
      <AuthProvider>
        <VerifyAccountDialog
          request={{ member: memberView(member, false), allowedMethods, fromPath: '/events' }}
          onClose={() => undefined}
        />
      </AuthProvider>
    </MemoryRouter>,
  );
}

async function readyBrowser(): Promise<FakeBrowser> {
  const browser = installFakeBrowser({ users: [userB] });
  browser.members = [memberA, staffB];
  browser.active = userA;
  browser.activeMemberId = memberA.id;
  browser.on('POST /api/v1/auth/passkeys/login/options', () =>
    Response.json({ challenge_id: 'challenge-1', options: { challenge: 'AAAA', rpId: 'app.test' } }),
  );
  browser.on('POST /api/v1/auth/oauth/google/start', () =>
    Response.json({ authorize_url: 'https://accounts.google.com/o/oauth2/v2/auth?state=s' }),
  );
  return browser;
}

beforeEach(() => {
  clearCsrfToken();
  sessionStorage.clear();
  broadcast = installBroadcastChannel();
  vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
  vi.stubGlobal('PublicKeyCredential', {
    isConditionalMediationAvailable: async () => true,
    isUserVerifyingPlatformAuthenticatorAvailable: async () => true,
  });
  credentialsGet = vi.fn().mockResolvedValue(null);
  Object.defineProperty(navigator, 'credentials', { value: { get: credentialsGet }, configurable: true });
});

afterEach(() => {
  cleanup();
  broadcast.restore();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'credentials');
  eventStreamManager.reset();
  clearCsrfToken();
  sessionStorage.clear();
  resetAccountsApiForTests();
});

describe('VerifyAccountDialog', () => {
  it('a privileged account gets only step-up-strength sign-ins, each bound to that account', async () => {
    const browser = await readyBrowser();
    const redirect = vi.spyOn(oauthRedirect, 'redirectToOAuthAuthorizeUrl').mockImplementation(() => undefined);
    renderDialog(staffB, ['password', 'passkey', 'google_oauth']);

    const dialog = await screen.findByRole('dialog', { name: "Verify it's you" });
    expect(within(dialog).getByText(/needs a full sign-in each time you switch to it/)).toBeInTheDocument();
    const email = within(dialog).getByLabelText(/^Email/);
    expect(email).toHaveValue(userB.email);
    expect(email).toHaveAttribute('readonly');
    expect(email).not.toHaveAttribute('autocomplete', 'username webauthn');
    const passkey = await within(dialog).findByRole('button', { name: 'Use a passkey' });
    expect(within(dialog).getByRole('button', { name: 'Continue with Google' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('link', { name: 'Forgot password?' })).toBeNull();

    // No one-tap passkey autofill here: focusing the email starts nothing.
    fireEvent.focus(email);
    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/bootstrap').length).toBeGreaterThan(0));
    expect(browser.calls('POST', '/api/v1/auth/passkeys/login/options')).toHaveLength(0);

    fireEvent.click(passkey);
    expect(await within(dialog).findByText('No passkey was selected.')).toBeInTheDocument();
    expect(browser.calls('POST', '/api/v1/auth/passkeys/login/options').map((r) => r.body)).toEqual([
      { reauth_account_id: staffB.id },
    ]);
    expect(credentialsGet).toHaveBeenCalledTimes(1);
    expect(credentialsGet.mock.calls[0][0]).not.toHaveProperty('mediation');

    fireEvent.click(within(dialog).getByRole('button', { name: 'Continue with Google' }));
    await waitFor(() => expect(redirect).toHaveBeenCalledTimes(1));
    expect(browser.calls('POST', '/api/v1/auth/oauth/google/start').map((r) => r.body)).toEqual([
      { intent: 'add_account', redirect_after: '/events', reauth_account_id: staffB.id },
    ]);
    // A 2FA step after Google repeats the target (see googleReauthTarget.ts).
    expect(readGoogleReauthTarget()).toBe(staffB.id);
  });

  it('the password step names the account (reauth_account_id)', async () => {
    const browser = await readyBrowser();
    renderDialog(staffB, ['password', 'passkey', 'google_oauth']);
    const dialog = await screen.findByRole('dialog', { name: "Verify it's you" });
    fireEvent.change(within(dialog).getByLabelText(/^Password/), { target: { value: 'Password123!' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(browser.calls('POST', '/api/v1/auth/login')).toHaveLength(1));
    expect(browser.calls('POST', '/api/v1/auth/login')[0].body).toEqual({
      email: userB.email,
      password: 'Password123!',
      intent: 'add_account',
      reauth_account_id: staffB.id,
    });
  });

  it('offers only the methods the account has', async () => {
    await readyBrowser();
    renderDialog(staffB, ['password']);
    const dialog = await screen.findByRole('dialog', { name: "Verify it's you" });
    expect(within(dialog).getByLabelText(/^Password/)).toBeInTheDocument();
    await waitFor(() => expect(within(dialog).queryByRole('button', { name: 'Use a passkey' })).toBeNull());
    expect(within(dialog).queryByRole('button', { name: 'Continue with Google' })).toBeNull();
  });

  it.each([
    ['an ordinary account', { privileged: false, reason: 'session_ended' as const }],
    ['a locked privileged account', { privileged: true, reason: 'locked' as const }],
  ])('reads "Sign in again" for %s', async (_label, overrides) => {
    await readyBrowser();
    renderDialog({ ...staffB, ...overrides }, null);
    const dialog = await screen.findByRole('dialog', { name: 'Sign in again' });
    expect(within(dialog).queryByText(/needs a full sign-in each time/)).toBeNull();
  });
});
