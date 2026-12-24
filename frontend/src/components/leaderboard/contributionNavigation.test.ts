import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { NavigateFunction } from 'react-router-dom';
import { navigateToContributions, PRELOAD_WAIT_MS } from './contributionNavigation';

// The page chunk loads only when the test opens the gate, so a click can beat the preload.
const gate = vi.hoisted(() => {
  let open: () => void = () => undefined;
  const opened = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { opened, open: () => open() };
});
vi.mock('../../pages/public/MemberContributionsPage', async () => {
  await gate.opened;
  return { MemberContributionsPage: () => null };
});

const HREF = '/members/m-1/contributions';
const STATE = { memberName: 'Minh Builder', focusHeading: true };
const root = document.documentElement;

type StartViewTransition = (cb: () => void) => {
  finished: Promise<void>;
  ready: Promise<void>;
  updateCallbackDone: Promise<void>;
};

function stubViewTransition() {
  const start = vi.fn<StartViewTransition>((cb) => {
    cb();
    return { finished: Promise.resolve(), ready: Promise.resolve(), updateCallbackDone: Promise.resolve() };
  });
  Object.defineProperty(document, 'startViewTransition', { configurable: true, writable: true, value: start });
  return start;
}

function mockReducedMotion(reduce: boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({ matches: reduce && query.includes('reduce'), media: query }),
  });
}

describe('navigateToContributions', () => {
  let navigate: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    navigate = vi.fn();
    mockReducedMotion(false);
  });

  afterEach(() => {
    vi.useRealTimers();
    Reflect.deleteProperty(document, 'startViewTransition');
    Reflect.deleteProperty(window, 'matchMedia');
    root.removeAttribute('data-theme-transition');
    root.removeAttribute('data-page-transition');
  });

  it('navigates without a transition when the chunk misses the 300 ms wait (runs first: gate closed)', async () => {
    vi.useFakeTimers();
    const start = stubViewTransition();
    const done = navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder');
    expect(root).toHaveAttribute('data-page-transition');
    expect(navigate).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(PRELOAD_WAIT_MS);
    await done;

    expect(start).not.toHaveBeenCalled();
    expect(navigate).toHaveBeenCalledWith(HREF, { state: STATE });
    expect(root).not.toHaveAttribute('data-page-transition');
    gate.open();
  });

  it('view-transition path: flushSync navigation inside the transition, attribute removed after finished', async () => {
    gate.open();
    let attributeDuringUpdate: boolean | null = null;
    const start = stubViewTransition();
    navigate.mockImplementation(() => {
      attributeDuringUpdate = root.hasAttribute('data-page-transition');
    });

    await navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder');

    expect(start).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith(HREF, { state: STATE, flushSync: true });
    expect(attributeDuringUpdate).toBe(true);
    expect(root).not.toHaveAttribute('data-page-transition');
  });

  it('reduced-motion path: plain navigate, no transition, attribute removed', async () => {
    mockReducedMotion(true);
    const start = stubViewTransition();
    await navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder');
    expect(start).not.toHaveBeenCalled();
    expect(navigate).toHaveBeenCalledWith(HREF, { state: STATE });
    expect(root).not.toHaveAttribute('data-page-transition');
  });

  it('unsupported path (no startViewTransition): plain navigate, attribute removed', async () => {
    expect('startViewTransition' in document).toBe(false);
    await navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder');
    expect(navigate).toHaveBeenCalledWith(HREF, { state: STATE });
    expect(root).not.toHaveAttribute('data-page-transition');
  });

  it('skips the transition while an ink spread runs (data-theme-transition)', async () => {
    root.setAttribute('data-theme-transition', 'ink-spread');
    const start = stubViewTransition();
    await navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder');
    expect(start).not.toHaveBeenCalled();
    expect(navigate).toHaveBeenCalledWith(HREF, { state: STATE });
    expect(root).not.toHaveAttribute('data-page-transition');
    expect(root).toHaveAttribute('data-theme-transition', 'ink-spread');
  });

  it('removes the attribute even when navigate throws', async () => {
    navigate.mockImplementation(() => {
      throw new Error('boom');
    });
    await expect(
      navigateToContributions(navigate as unknown as NavigateFunction, HREF, 'Minh Builder'),
    ).rejects.toThrow('boom');
    expect(root).not.toHaveAttribute('data-page-transition');
  });
});
