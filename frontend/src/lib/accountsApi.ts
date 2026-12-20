/**
 * Accounts signed in on this browser (ADR-multi-account 3.5, 3.9.5).
 *
 * - A 404 on the list (an API without multi-account) means "disabled", like a bootstrap without
 *   the `multi_account` block (3.9.7, MA-T14-06).
 * - A group request answered 409 `account_group_changed` is sent once more with whatever group
 *   cookie the browser holds by then. A second 409, or a bootstrap that reports `out_of_sync`,
 *   marks this browser's account list out of sync; the UI then offers Regroup (3.9.5).
 *
 * The list lives only in memory; nothing here touches web storage.
 */
import { ApiError, apiFetch } from './api';
import type {
  AccountListResponse,
  AccountMemberView,
  AdminMultiAccountSettingsView,
  LogoutAllAccountsResponse,
  MultiAccountBootstrapView,
  RegroupResponse,
  RemoveAccountResponse,
  SwitchAccountResponse,
} from '../types/api';

/** The most accounts one browser can hold (`limit` of the list; enforced by the server). */
export const MAX_ACCOUNTS_PER_BROWSER = 5;

export interface AccountRequestOptions {
  signal?: AbortSignal;
  /** Sent from the transition overlay (see `ApiRequestOptions.accountOverlay`). */
  accountOverlay?: boolean;
}

// Out-of-sync state of this browser's account list (memory only, per page).

let outOfSync = false;
const outOfSyncListeners = new Set<() => void>();

function setOutOfSync(next: boolean): void {
  if (outOfSync === next) return;
  outOfSync = next;
  for (const listener of Array.from(outOfSyncListeners)) listener();
}

export function isAccountGroupOutOfSync(): boolean {
  return outOfSync;
}

export function subscribeAccountGroupSync(listener: () => void): () => void {
  outOfSyncListeners.add(listener);
  return () => {
    outOfSyncListeners.delete(listener);
  };
}

/** Every bootstrap decides afresh: `out_of_sync` is reported only while the token is lost. */
export function noteBootstrapAccountGroupState(block: MultiAccountBootstrapView | null | undefined): void {
  setOutOfSync(block?.out_of_sync === true);
}

export function isAccountGroupChanged(err: unknown): boolean {
  return err instanceof ApiError && err.status === 409 && err.code === 'account_group_changed';
}

/** One more attempt after a 409 `account_group_changed`; a second one marks the list out of sync. */
async function withGroupRetry<T>(send: () => Promise<T>): Promise<T> {
  try {
    return await send();
  } catch (err) {
    if (!isAccountGroupChanged(err)) throw err;
  }
  try {
    return await send();
  } catch (err) {
    if (isAccountGroupChanged(err)) setOutOfSync(true);
    throw err;
  }
}

/** `true` when the bootstrap block says multi-account is on for this browser. */
export function isMultiAccountEnabled(block: MultiAccountBootstrapView | null | undefined): boolean {
  return block?.enabled === true;
}

/** Members of this browser's group (an active session outside the group has `id: null`). */
export function memberCount(list: AccountListResponse | null): number {
  return list ? list.accounts.filter((account) => account.id !== null).length : 0;
}

/**
 * The active session is not a member of a full group (a session created by an older release):
 * switching away answers 409 `account_limit_reached` (ADR 3.5.4, MA-T4-12).
 */
export function isSwitchBlockedByLimit(list: AccountListResponse | null): boolean {
  if (!list) return false;
  const active = list.accounts.find((account) => account.active);
  return Boolean(active && active.id === null && memberCount(list) >= list.limit);
}

/** Wording of a member that needs a sign-in before it can be used (ADR 3.5.4). */
export function memberReauthLabel(member: AccountMemberView): "Verify it's you" | 'Sign in again' {
  return member.privileged && member.reason !== 'locked' ? "Verify it's you" : 'Sign in again';
}

/** Badge text of a member that is not ready to switch to; `null` when it is. */
export function memberStateLabel(member: AccountMemberView): string | null {
  if (member.state === 'reauth_required') return memberReauthLabel(member);
  if (member.state === 'unavailable') {
    return member.reason === 'deactivated' ? 'Deactivated' : 'Suspended';
  }
  return null;
}

/**
 * `GET /api/v1/auth/accounts`. Resolves `null` when the API has no multi-account support (404).
 * A successful answer also clears the out-of-sync state.
 */
export async function listAccounts(options: AccountRequestOptions = {}): Promise<AccountListResponse | null> {
  try {
    const list = await withGroupRetry(() =>
      apiFetch<AccountListResponse>('/api/v1/auth/accounts', {
        signal: options.signal,
        skipAuthRedirect: true,
        retryOnTransient: false,
        accountOverlay: options.accountOverlay,
      }),
    );
    setOutOfSync(false);
    return list;
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) return null;
    throw err;
  }
}

export function switchAccount(
  accountId: string,
  options: AccountRequestOptions = {},
): Promise<SwitchAccountResponse> {
  return withGroupRetry(() =>
    apiFetch<SwitchAccountResponse>('/api/v1/auth/accounts/switch', {
      method: 'POST',
      body: { account_id: accountId },
      skipAuthRedirect: true,
      accountOverlay: options.accountOverlay,
    }),
  );
}

export function removeAccount(accountId: string): Promise<RemoveAccountResponse> {
  return withGroupRetry(() =>
    apiFetch<RemoveAccountResponse>('/api/v1/auth/accounts/remove', {
      method: 'POST',
      body: { account_id: accountId },
      skipAuthRedirect: true,
    }),
  );
}

/** "Sign out of all accounts on this browser"; works with or without a group. */
export function logoutAllAccounts(): Promise<LogoutAllAccountsResponse> {
  return apiFetch<LogoutAllAccountsResponse>('/api/v1/auth/accounts/logout-all', {
    method: 'POST',
    body: {},
    skipAuthRedirect: true,
  });
}

/**
 * "Start a new account list on this browser". A 409 `account_group_in_sync` means the token was
 * fine after all; the caller only reloads the list.
 */
export async function regroupAccounts(): Promise<RegroupResponse> {
  const result = await apiFetch<RegroupResponse>('/api/v1/auth/accounts/regroup', {
    method: 'POST',
    body: {},
  });
  setOutOfSync(false);
  return result;
}

export function getAdminMultiAccountSettings(signal?: AbortSignal): Promise<AdminMultiAccountSettingsView> {
  return apiFetch<AdminMultiAccountSettingsView>('/api/v1/admin/settings/multi-account', { signal });
}

export function updateAdminMultiAccountSettings(enabled: boolean): Promise<AdminMultiAccountSettingsView> {
  return apiFetch<AdminMultiAccountSettingsView>('/api/v1/admin/settings/multi-account', {
    method: 'PATCH',
    body: { enabled },
    retryOnTransient: false,
  });
}

/** Test helper: a fresh page instance. */
export function resetAccountsApiForTests(): void {
  outOfSync = false;
  outOfSyncListeners.clear();
}
