import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MAX_ACCOUNTS_PER_BROWSER,
  isAccountGroupOutOfSync,
  isMultiAccountEnabled,
  isSwitchBlockedByLimit,
  listAccounts,
  logoutAllAccounts,
  memberReauthLabel,
  memberStateLabel,
  noteBootstrapAccountGroupState,
  regroupAccounts,
  removeAccount,
  resetAccountsApiForTests,
  subscribeAccountGroupSync,
  switchAccount,
} from '../accountsApi';
import { ApiError, addAccountFields, beginPasskeyLogin, finishPasskeyLogin, startGoogleOAuth } from '../api';
import { clearCsrfToken, setCsrfToken } from '../csrf';
import { installFakeBrowser, makeUser, memberId, memberView, type FakeMember } from '../../test/multiAccountServer';
import type { AccountListResponse } from '../../types/api';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com');
const memberA: FakeMember = { id: memberId(1), user: userA };
const memberB: FakeMember = { id: memberId(2), user: userB };

beforeEach(() => {
  clearCsrfToken();
  setCsrfToken(`a.${userA.id}`);
});

afterEach(() => {
  vi.restoreAllMocks();
  clearCsrfToken();
  resetAccountsApiForTests();
});

describe('MA-T14-06: an API without multi-account means "disabled"', () => {
  it('a 404 on the account list resolves null, and a bootstrap without the block is off', async () => {
    installFakeBrowser({ active: userA, listUnsupported: true });
    await expect(listAccounts()).resolves.toBeNull();
    expect(isAccountGroupOutOfSync()).toBe(false);

    expect(isMultiAccountEnabled(undefined)).toBe(false);
    expect(isMultiAccountEnabled(null)).toBe(false);
    expect(isMultiAccountEnabled({ enabled: false })).toBe(false);
    expect(isMultiAccountEnabled({ enabled: true })).toBe(true);
  });

  it('plain sign-ins keep the old request shape; only add and re-auth send intent', async () => {
    const browser = installFakeBrowser({ active: null });
    expect(addAccountFields(undefined)).toEqual({});
    expect(addAccountFields(null)).toEqual({});
    expect(addAccountFields({})).toEqual({ intent: 'add_account' });
    expect(addAccountFields({ reauthAccountId: memberB.id })).toEqual({
      intent: 'add_account',
      reauth_account_id: memberB.id,
    });

    await beginPasskeyLogin().catch(() => undefined);
    await beginPasskeyLogin({ reauthAccountId: memberB.id }).catch(() => undefined);
    const options = browser.calls('POST', '/api/v1/auth/passkeys/login/options');
    expect(options).toHaveLength(2);
    expect(options[0].body).toBeNull();
    expect(options[1].body).toEqual({ reauth_account_id: memberB.id });

    const payload = { challenge_id: 'ch-1', credential: { id: 'cred' } } as unknown as Parameters<
      typeof finishPasskeyLogin
    >[0];
    await finishPasskeyLogin(payload).catch(() => undefined);
    await finishPasskeyLogin(payload, { add: { reauthAccountId: null } }).catch(() => undefined);
    const finishes = browser.calls('POST', '/api/v1/auth/passkeys/login/finish');
    expect(finishes[0].body).toEqual({ challenge_id: 'ch-1', credential: { id: 'cred' } });
    expect(finishes[1].body).toEqual({ challenge_id: 'ch-1', credential: { id: 'cred' }, intent: 'add_account' });

    await startGoogleOAuth({ intent: 'login', redirect_after: '/events' }).catch(() => undefined);
    await startGoogleOAuth({ intent: 'add_account', redirect_after: '/', reauth_account_id: null }).catch(
      () => undefined,
    );
    const starts = browser.calls('POST', '/api/v1/auth/oauth/google/start');
    expect(starts[0].body).toEqual({ intent: 'login', redirect_after: '/events' });
    expect(starts[1].body).toEqual({ intent: 'add_account', redirect_after: '/' });
  });
});

describe('409 account_group_changed', () => {
  it('a group request is sent once more; a second 409 marks the list out of sync', async () => {
    const browser = installFakeBrowser({ active: userA, activeMemberId: memberA.id, members: [memberA, memberB] });
    let answers = 0;
    browser.on('GET /api/v1/auth/accounts', () => {
      answers += 1;
      // The first answer races a token rotation; the retry carries the rotated cookie.
      return answers === 1 ? Response.json({ error: 'account_group_changed' }, { status: 409 }) : undefined;
    });
    const list = await listAccounts();
    expect(list?.accounts.map((a) => a.id)).toEqual([memberA.id, memberB.id]);
    expect(browser.calls('GET', '/api/v1/auth/accounts')).toHaveLength(2);
    expect(isAccountGroupOutOfSync()).toBe(false);

    const listener = vi.fn();
    const unsubscribe = subscribeAccountGroupSync(listener);
    browser.outOfSync = true;
    await expect(switchAccount(memberB.id)).rejects.toMatchObject({ status: 409, code: 'account_group_changed' });
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(2);
    expect(isAccountGroupOutOfSync()).toBe(true);
    expect(listener).toHaveBeenCalledTimes(1);

    await expect(removeAccount(memberB.id)).rejects.toBeInstanceOf(ApiError);
    expect(browser.calls('POST', '/api/v1/auth/accounts/remove')).toHaveLength(2);

    // Regroup clears the state; so does a bootstrap that no longer reports out_of_sync.
    await regroupAccounts();
    expect(isAccountGroupOutOfSync()).toBe(false);
    noteBootstrapAccountGroupState({ enabled: true, out_of_sync: true });
    expect(isAccountGroupOutOfSync()).toBe(true);
    noteBootstrapAccountGroupState({ enabled: true, account_count: 2 });
    expect(isAccountGroupOutOfSync()).toBe(false);
    unsubscribe();
  });

  it('other errors are not retried, and Logout All Accounts is sent once', async () => {
    const browser = installFakeBrowser({ active: userA, activeMemberId: memberA.id, members: [memberA, memberB] });
    browser.on('POST /api/v1/auth/accounts/switch', () =>
      Response.json({ error: 'account_unavailable', errors: { reason: 'suspended' } }, { status: 403 }),
    );
    await expect(switchAccount(memberB.id)).rejects.toMatchObject({ status: 403, code: 'account_unavailable' });
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(1);

    browser.on('POST /api/v1/auth/accounts/logout-all', () =>
      Response.json({ error: 'account_group_changed' }, { status: 409 }),
    );
    await expect(logoutAllAccounts()).rejects.toBeInstanceOf(ApiError);
    expect(browser.calls('POST', '/api/v1/auth/accounts/logout-all')).toHaveLength(1);
    expect(isAccountGroupOutOfSync()).toBe(false);
  });
});

describe('member wording (ADR-multi-account 3.5.4)', () => {
  const reauth = (overrides: Partial<FakeMember>) =>
    memberView({ id: memberB.id, user: userB, state: 'reauth_required', reason: 'session_ended', ...overrides }, false);

  it('privileged members read "Verify it\'s you" unless locked; everyone else "Sign in again"', () => {
    expect(memberReauthLabel(reauth({ privileged: true, reason: 'privileged' }))).toBe("Verify it's you");
    expect(memberReauthLabel(reauth({ privileged: true, reason: 'session_ended' }))).toBe("Verify it's you");
    expect(memberReauthLabel(reauth({ privileged: true, reason: 'locked' }))).toBe('Sign in again');
    expect(memberReauthLabel(reauth({ privileged: false }))).toBe('Sign in again');
    expect(memberStateLabel(memberView(memberB, false))).toBeNull();
    expect(memberStateLabel(reauth({ state: 'unavailable', reason: 'suspended' }))).toBe('Suspended');
    expect(memberStateLabel(reauth({ state: 'unavailable', reason: 'deactivated' }))).toBe('Deactivated');
  });

  it('MA-T4-12: an active session outside a full group blocks switching', () => {
    const others = Array.from({ length: MAX_ACCOUNTS_PER_BROWSER }, (_, i) =>
      memberView({ id: memberId(10 + i), user: makeUser(`user-${i}`, `Member ${i}`, `m${i}@example.com`) }, false),
    );
    const outside: AccountListResponse = {
      enabled: true,
      limit: 5,
      accounts: [{ ...memberView(memberA, true), id: null }, ...others],
    };
    expect(isSwitchBlockedByLimit(outside)).toBe(true);
    expect(isSwitchBlockedByLimit({ ...outside, accounts: outside.accounts.slice(0, 5) })).toBe(false);
    expect(isSwitchBlockedByLimit({ enabled: true, limit: 5, accounts: [memberView(memberA, true), ...others.slice(0, 4)] })).toBe(false);
    expect(isSwitchBlockedByLimit(null)).toBe(false);
  });
});
