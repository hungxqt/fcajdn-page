import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { isServerConfirmed, noteServerDate, offlineNow } from '../offlineClock';
import { runOfflineStoreMaintenance, saveOfflinePack } from '../offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../offlineSession';
import {
  actAs,
  DAY,
  EVENT_E,
  installOfflineTestEnvironment,
  makePack,
  OWNER_A,
  uninstallOfflineTestEnvironment,
  type OfflineTestEnvironment,
} from './offlineTestUtils';

/** ADR-multi-account 3.10.3 and revision 4 A3: the server-adjusted clock of the offline store. */
describe('offlineClock', () => {
  let env: OfflineTestEnvironment;

  beforeEach(() => {
    env = installOfflineTestEnvironment('2026-12-20T09:00:00Z');
  });

  afterEach(() => {
    uninstallOfflineTestEnvironment();
  });

  it('uses the device clock until a server response, which confirms the time for this page session', () => {
    expect(isServerConfirmed()).toBe(false);
    expect(offlineNow()).toBe(env.clock.wall);

    // The device runs 5 minutes behind the server.
    const server = env.clock.wall + 5 * 60_000;
    noteServerDate(new Date(server).toUTCString());

    expect(isServerConfirmed()).toBe(true);
    expect(offlineNow()).toBe(server);
    env.clock.advance(60_000);
    expect(offlineNow()).toBe(server + 60_000);
  });

  it('ignores a missing or malformed Date header and keeps the previous offset', () => {
    noteServerDate(new Date(env.clock.wall + 1_000).toUTCString());
    const before = offlineNow();
    noteServerDate(null);
    noteServerDate('not a date');
    expect(offlineNow()).toBe(before);
    expect(isServerConfirmed()).toBe(true);
  });

  it('MA-T13-13: a device clock set forward or back after the offset was learned voids the confirmation', () => {
    env.confirmServerTime();
    expect(isServerConfirmed()).toBe(true);

    env.clock.setWall(env.clock.wall + 2 * DAY);
    expect(isServerConfirmed()).toBe(false);

    // Back to the true time: steady again.
    env.clock.setWall(env.clock.wall - 2 * DAY);
    expect(isServerConfirmed()).toBe(true);

    env.clock.setWall(env.clock.wall - 2 * DAY);
    expect(isServerConfirmed()).toBe(false);

    // The next server response confirms the time again.
    env.confirmServerTime(env.clock.wall + 2 * DAY);
    expect(isServerConfirmed()).toBe(true);
    expect(Math.abs(offlineNow() - (env.clock.wall + 2 * DAY))).toBeLessThan(1_000);
  });

  it('the store persists the offset with its records and seeds it after a restart, unconfirmed', async () => {
    const server = env.clock.wall - 3 * 60 * 60_000;
    noteServerDate(new Date(server).toUTCString());
    actAs(OWNER_A);
    noteOwnerSessionExpiry(OWNER_A, 8 * 3600);
    await saveOfflinePack(await makePack(EVENT_E, server));
    expect(env.data.get('meta')?.get('serverClockOffsetMs')).toBe(server - env.clock.wall);

    env.restart();
    actAs(OWNER_A);
    await runOfflineStoreMaintenance();
    // A device clock set back does not extend retention: the persisted offset still applies.
    expect(offlineNow()).toBe(server);
    expect(isServerConfirmed()).toBe(false);
  });

  it('learning the time never creates the store', async () => {
    noteServerDate(new Date(env.clock.wall).toUTCString());
    await Promise.resolve();
    await Promise.resolve();
    expect(env.data.size).toBe(0);
  });
});
