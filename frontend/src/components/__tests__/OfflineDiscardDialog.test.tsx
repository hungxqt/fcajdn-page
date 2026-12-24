/**
 * The owner's deliberate discard (ADR-multi-account 3.10.5, R7, A6): online only, a first
 * confirmation and a second one stating the count, asked again when the count changed, and
 * records deleted only after the audit endpoint answered 204.
 */
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { OfflineDiscardDialog } from '../check-in/OfflineDiscardDialog';
import { saveOfflinePack, verifyOfflineCredential } from '../../lib/offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../../lib/offlineSession';
import {
  actAs,
  EVENT_E,
  EVENT_F,
  installOfflineServer,
  installOfflineTestEnvironment,
  jsonError,
  makePack,
  makeTestUser,
  OWNER_A,
  OWNER_B,
  pendingRecordsOf,
  storeEntries,
  TICKET_CODES,
  uninstallOfflineTestEnvironment,
  type OfflineFakeServer,
  type OfflineTestEnvironment,
} from '../../lib/__tests__/offlineTestUtils';

const STAFF = { id: 'staff', name: 'Gate staff' };
let env: OfflineTestEnvironment;
let server: OfflineFakeServer;

async function scan(owner: string, eventId: string, codes: readonly string[]): Promise<void> {
  actAs(owner);
  noteOwnerSessionExpiry(owner, 8 * 3600);
  await saveOfflinePack(await makePack(eventId, env.clock.wall));
  for (const code of codes) await verifyOfflineCredential(eventId, { method: 'manual', ticket_id: code }, STAFF);
}

function discardRequests() {
  return server.requests.filter((r) => r.url === '/api/v1/me/offline-check-ins/discards');
}

function openDialog(onDiscarded = vi.fn(), onClose = vi.fn()) {
  render(
    <OfflineDiscardDialog open eventId={EVENT_E} eventTitle="Gate Day" onClose={onClose} onDiscarded={onDiscarded} />,
  );
  return { onDiscarded, onClose };
}

async function continueToCount() {
  const first = await screen.findByRole('dialog', { name: 'Discard check-ins recorded offline?' });
  const button = within(first).getByRole('button', { name: 'Continue' });
  // A pointer press focuses the button first, as in a browser.
  button.focus();
  fireEvent.click(button);
}

beforeEach(async () => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  // B's records of E and A's records of E and F.
  await scan(OWNER_B, EVENT_E, TICKET_CODES.slice(0, 1));
  await scan(OWNER_A, EVENT_F, TICKET_CODES.slice(0, 1));
  await scan(OWNER_A, EVENT_E, TICKET_CODES.slice(0, 2));
  server = installOfflineServer(env, makeTestUser(OWNER_A, 'Staff An'));
});

afterEach(() => {
  cleanup();
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
});

describe('OfflineDiscardDialog', () => {
  it('MA-T13-07: 204 deletes exactly the owner\'s records of that event, after two confirmations', async () => {
    const { onDiscarded } = openDialog();
    await continueToCount();
    const second = await screen.findByRole('dialog', { name: 'Delete 2 check-ins?' });
    expect(
      within(second).getByText(
        'Permanently delete 2 check-ins recorded offline for Gate Day? They were never synced. These attendees will not be marked as checked in, and this cannot be undone.',
      ),
    ).toBeInTheDocument();
    // The safe action has the focus.
    await waitFor(() => expect(within(second).getByRole('button', { name: 'Cancel' })).toHaveFocus());
    fireEvent.click(within(second).getByRole('button', { name: 'Delete 2 check-ins' }));

    await waitFor(() => expect(onDiscarded).toHaveBeenCalledWith(2));
    expect(discardRequests()).toHaveLength(1);
    expect(discardRequests()[0].body).toEqual({ event_id: EVENT_E, count: 2 });
    expect(discardRequests()[0].headers.get('X-Account-Context')).toBe(OWNER_A);
    const aRecords = pendingRecordsOf(env.data, OWNER_A);
    expect(aRecords.map((r) => r.eventId)).toEqual([EVENT_F]);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(1);
  });

  it('MA-T13-07: offline, discarding is unavailable and nothing is sent', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    openDialog();
    const first = await screen.findByRole('dialog', { name: 'Discard check-ins recorded offline?' });
    expect(within(first).getByRole('button', { name: 'Continue' })).toBeDisabled();
    expect(within(first).getByText(/Deleting needs a connection/)).toBeInTheDocument();
    expect(discardRequests()).toHaveLength(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
  });

  it('MA-T13-07: a count that changed between the dialogs is shown and asked again', async () => {
    const { onDiscarded } = openDialog();
    await continueToCount();
    const second = await screen.findByRole('dialog', { name: 'Delete 2 check-ins?' });
    // Another scan arrives (another tab of the owner) before the confirmation.
    await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[2] }, STAFF);
    fireEvent.click(within(second).getByRole('button', { name: 'Delete 2 check-ins' }));

    const asked = await screen.findByRole('dialog', { name: 'Delete 3 check-ins?' });
    expect(within(asked).getByText('The number of check-ins changed to 3. Check it and confirm again.')).toBeVisible();
    expect(discardRequests()).toHaveLength(0);
    expect(onDiscarded).not.toHaveBeenCalled();

    fireEvent.click(within(asked).getByRole('button', { name: 'Delete 3 check-ins' }));
    await waitFor(() => expect(onDiscarded).toHaveBeenCalledWith(3));
    expect(discardRequests()[0].body).toEqual({ event_id: EVENT_E, count: 3 });
  });

  it.each([
    [401, 'unauthorized'],
    [409, 'account_context_mismatch'],
    [404, 'not_found'],
    [503, 'service_unavailable'],
  ])('MA-T13-07: a %s answer deletes nothing', async (status, code) => {
    server.responders.push((req) =>
      req.url === '/api/v1/me/offline-check-ins/discards'
        ? jsonError(status, code, code === 'account_context_mismatch' ? { reason: 'identity_changed' } : undefined)
        : undefined,
    );
    const { onDiscarded } = openDialog();
    await continueToCount();
    const second = await screen.findByRole('dialog', { name: 'Delete 2 check-ins?' });
    fireEvent.click(within(second).getByRole('button', { name: 'Delete 2 check-ins' }));
    expect(await within(second).findByText(/^Nothing was deleted\./)).toBeVisible();
    expect(onDiscarded).not.toHaveBeenCalled();
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(storeEntries(env.data, 'quarantine')).toHaveLength(0);
  });

  it('is never offered another account\'s records: B\'s dialog counts B\'s only', async () => {
    actAs(OWNER_B);
    openDialog();
    await continueToCount();
    expect(await screen.findByRole('dialog', { name: 'Delete 1 check-in?' })).toBeInTheDocument();
  });
});
