import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  applyBootstrapIdentity,
  beginAccountIdentityLifecycle,
  expectAccountIdentity,
  getAccountContextSnapshot,
  getCurrentAccountContext,
  getFirstRenderedUserPid,
  isAccountContextBlocked,
  isValidAccountContextValue,
  releaseAccountIdentityWaiters,
  resetAccountContextForTests,
  subscribeAccountContext,
  whenAccountIdentitySettled,
} from '../accountContext';

const A = '0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01';
const B = '6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02';

afterEach(() => {
  resetAccountContextForTests();
});

describe('accountContext identity table (ADR-multi-account 3.9.1)', () => {
  it('starts unknown, then follows the first user in place', () => {
    expect(getCurrentAccountContext()).toBeNull();
    expect(getFirstRenderedUserPid()).toBeNull();
    expect(applyBootstrapIdentity(A)).toBe('in_place');
    expect(getCurrentAccountContext()).toBe(A);
    expect(getFirstRenderedUserPid()).toBe(A);
    expect(applyBootstrapIdentity(A)).toBe('in_place');
  });

  it('blocks and asks for a reload when another user appears, keeping the rendered identity', () => {
    applyBootstrapIdentity(A);
    expect(applyBootstrapIdentity(B)).toBe('reload');
    expect(isAccountContextBlocked()).toBe(true);
    expect(getAccountContextSnapshot()).toMatchObject({ current: A, blockedBy: B, mode: 'blocked' });

    // The browser returns to the account this page was built for: unblock in place.
    expect(applyBootstrapIdentity(A)).toBe('in_place');
    expect(isAccountContextBlocked()).toBe(false);
    expect(getAccountContextSnapshot().blockedBy).toBeNull();
  });

  it('MA-T3-14: A, then anonymous in place, then B reloads before anything renders as B', () => {
    expect(applyBootstrapIdentity(A)).toBe('in_place');
    expect(applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT)).toBe('in_place');
    expect(getCurrentAccountContext()).toBe(ANONYMOUS_ACCOUNT_CONTEXT);
    // The first rendered pid survives the signed-out state.
    expect(getFirstRenderedUserPid()).toBe(A);
    expect(applyBootstrapIdentity(B)).toBe('reload');
    expect(getCurrentAccountContext()).toBe(ANONYMOUS_ACCOUNT_CONTEXT);
    // Signing back in as A in that tab updates in place.
    expect(applyBootstrapIdentity(A)).toBe('in_place');
  });

  it('MA-T3-14: a page that never rendered a user updates in place', () => {
    expect(applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT)).toBe('in_place');
    expect(applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT)).toBe('in_place');
    expect(applyBootstrapIdentity(B)).toBe('in_place');
    expect(getFirstRenderedUserPid()).toBe(B);
  });

  it('anonymous always updates in place, also while blocked', () => {
    applyBootstrapIdentity(A);
    applyBootstrapIdentity(B);
    expect(applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT)).toBe('in_place');
    expect(isAccountContextBlocked()).toBe(false);
    expect(getFirstRenderedUserPid()).toBe(A);
  });

  it('notifies subscribers with a new snapshot only on change', () => {
    const listener = vi.fn();
    const unsubscribe = subscribeAccountContext(listener);
    applyBootstrapIdentity(A);
    const first = getAccountContextSnapshot();
    applyBootstrapIdentity(A);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(getAccountContextSnapshot()).toBe(first);
    applyBootstrapIdentity(B);
    expect(listener).toHaveBeenCalledTimes(2);
    unsubscribe();
    applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it('settles waiting requests on the first identity or on a failed first bootstrap', async () => {
    // Without a provider nothing waits.
    await expect(whenAccountIdentitySettled()).resolves.toBeUndefined();

    expectAccountIdentity();
    let settled = false;
    const waiting = whenAccountIdentitySettled().then(() => {
      settled = true;
    });
    await Promise.resolve();
    expect(settled).toBe(false);
    applyBootstrapIdentity(A);
    await waiting;
    expect(settled).toBe(true);

    resetAccountContextForTests();
    expectAccountIdentity();
    const released = whenAccountIdentitySettled();
    releaseAccountIdentityWaiters();
    await expect(released).resolves.toBeUndefined();
    expect(getCurrentAccountContext()).toBeNull();
  });

  it('a new page lifecycle (the provider mounts) starts with no rendered user and waits again', async () => {
    applyBootstrapIdentity(A);
    applyBootstrapIdentity(B);
    beginAccountIdentityLifecycle();
    expect(getAccountContextSnapshot()).toMatchObject({
      current: null,
      firstRenderedUserPid: null,
      mode: 'normal',
      blockedBy: null,
    });
    let settled = false;
    const waiting = whenAccountIdentitySettled().then(() => {
      settled = true;
    });
    await Promise.resolve();
    expect(settled).toBe(false);
    expect(applyBootstrapIdentity(B)).toBe('in_place');
    await waiting;
    expect(getFirstRenderedUserPid()).toBe(B);
  });

  it('uses the server format rule for header values', () => {
    expect(isValidAccountContextValue('anonymous')).toBe(true);
    expect(isValidAccountContextValue(A)).toBe(true);
    expect(isValidAccountContextValue(A.toUpperCase())).toBe(false);
    expect(isValidAccountContextValue(`${A}0`)).toBe(false);
    expect(isValidAccountContextValue('x')).toBe(false);
    expect(isValidAccountContextValue('user-1')).toBe(false);
    expect(isValidAccountContextValue(null)).toBe(false);
    expect(isValidAccountContextValue(undefined)).toBe(false);
  });
});
