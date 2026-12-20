/**
 * The offline check-in guard before account operations (ADR-multi-account 3.10.5): it shows the
 * active account's own pending check-ins only, offers the ADR option sets, and deletes nothing
 * except through the owner's discard flow.
 */
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { OfflineCheckInGuardHost } from '../auth/OfflineCheckInGuardHost';
import { OTHER_ACCOUNTS_KEPT_SENTENCE } from '../auth/OfflineCheckInGuardDialog';
import { offlineCheckInGuard, type OfflineGuardOperation } from '../../lib/offlineCheckInGuard';
import { saveOfflinePack, verifyOfflineCredential } from '../../lib/offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../../lib/offlineSession';
import {
  actAs,
  EVENT_E,
  installOfflineServer,
  installOfflineTestEnvironment,
  makePack,
  makeTestUser,
  OWNER_A,
  OWNER_B,
  pendingRecordsOf,
  TICKET_CODES,
  uninstallOfflineTestEnvironment,
  type OfflineFakeServer,
  type OfflineTestEnvironment,
} from '../../lib/__tests__/offlineTestUtils';

const STAFF = { id: 'staff', name: 'Gate staff' };
let env: OfflineTestEnvironment;
let server: OfflineFakeServer;

async function scanAs(owner: string, codes: readonly string[]): Promise<void> {
  actAs(owner);
  noteOwnerSessionExpiry(owner, 8 * 3600);
  await saveOfflinePack(await makePack(EVENT_E, env.clock.wall));
  for (const code of codes) {
    await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: code }, STAFF);
  }
}

function startGuard(operation: OfflineGuardOperation) {
  let decision!: Promise<boolean>;
  act(() => {
    decision = offlineCheckInGuard({ operation });
  });
  return decision;
}

beforeEach(async () => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  // A recorded three check-ins earlier on this device; B, now active, recorded one.
  await scanAs(OWNER_A, TICKET_CODES.slice(0, 3));
  await scanAs(OWNER_B, TICKET_CODES.slice(3, 4));
  server = installOfflineServer(env, makeTestUser(OWNER_B, 'Staff Binh'));
  render(<OfflineCheckInGuardHost />);
});

afterEach(() => {
  cleanup();
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
});

describe('OfflineCheckInGuardDialog', () => {
  it('MA-T13-08: before a switch it lists the active account\'s own records only and offers "Sync now and switch" first', async () => {
    const decision = startGuard('switch');
    const dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    expect(within(dialog).queryByText(/^[34] check-ins?/)).not.toBeInTheDocument();
    expect(within(dialog).getByText(/1 check-in stays on this device\. Only you can sync it, after you sign in again, before/)).toBeInTheDocument();
    const buttons = within(dialog).getAllByRole('button').map((b) => b.textContent);
    expect(buttons).toEqual(expect.arrayContaining(['Cancel', 'Switch and keep them', 'Sync now and switch']));
    expect(within(dialog).queryByRole('button', { name: 'Discard and sign out' })).not.toBeInTheDocument();
    await waitFor(() => expect(within(dialog).getByRole('button', { name: 'Sync now and switch' })).toHaveFocus());
    expect(within(dialog).queryByText(OTHER_ACCOUNTS_KEPT_SENTENCE)).not.toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Switch and keep them' }));
    await expect(decision).resolves.toBe(true);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(1);
    expect(server.syncRequests()).toHaveLength(0);
  });

  it('Cancel stops the operation and changes nothing', async () => {
    const decision = startGuard('sign_out');
    const dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await expect(decision).resolves.toBe(false);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(1);
  });

  it('"Sync now and switch" syncs the own records, as the owner, then goes ahead', async () => {
    const decision = startGuard('switch');
    const dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Sync now and switch' }));
    await act(async () => {
      await expect(decision).resolves.toBe(true);
    });
    const [sync] = server.syncRequests();
    expect(sync.headers.get('X-Account-Context')).toBe(OWNER_B);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
  });

  it('MA-T13-06: "Sign out of all accounts" adds the fixed sentence; a single sign-out does not', async () => {
    const all = startGuard('sign_out_all_accounts');
    let dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    expect(within(dialog).getByText(OTHER_ACCOUNTS_KEPT_SENTENCE)).toBeInTheDocument();
    for (const name of ['Sync now and sign out', 'Sign out and keep them', 'Discard and sign out', 'Cancel']) {
      expect(within(dialog).getByRole('button', { name })).toBeInTheDocument();
    }
    fireEvent.click(within(dialog).getByRole('button', { name: 'Sign out and keep them' }));
    await expect(all).resolves.toBe(true);

    const single = startGuard('sign_out_all_devices');
    dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    expect(within(dialog).queryByText(OTHER_ACCOUNTS_KEPT_SENTENCE)).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await expect(single).resolves.toBe(false);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(1);
  });

  it('offline: syncing and discarding are unavailable; keeping is still possible', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const decision = startGuard('sign_out');
    const dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    expect(within(dialog).getByText('You are offline. Syncing needs a connection.')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Sync now and sign out' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: 'Discard and sign out' })).toBeDisabled();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Sign out and keep them' }));
    await expect(decision).resolves.toBe(true);
  });

  it('"Discard and sign out" runs the counted discard, then goes ahead', async () => {
    const decision = startGuard('sign_out');
    const dialog = await screen.findByRole('dialog', { name: '1 check-in waiting to sync' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Discard and sign out' }));
    const confirm = await screen.findByRole('dialog', { name: 'Delete 1 check-in?' });
    expect(within(confirm).getByText(/Permanently delete 1 check-in recorded offline for Event aaaa\? They were never synced\./)).toBeInTheDocument();
    fireEvent.click(within(confirm).getByRole('button', { name: 'Delete 1 check-in' }));
    await act(async () => {
      await expect(decision).resolves.toBe(true);
    });
    const discard = server.requests.find((r) => r.url === '/api/v1/me/offline-check-ins/discards');
    expect(discard?.body).toEqual({ event_id: EVENT_E, count: 1 });
    expect(discard?.headers.get('X-Account-Context')).toBe(OWNER_B);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
  });

  it('no dialog when the active account has nothing waiting, even if other accounts have', async () => {
    actAs('33333333-3333-4333-8333-333333333333');
    await expect(offlineCheckInGuard({ operation: 'switch' })).resolves.toBe(true);
    await expect(offlineCheckInGuard({ operation: 'sign_out_all_accounts' })).resolves.toBe(true);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(1);
  });
});
