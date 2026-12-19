import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  INK_CORE_RATIO,
  INK_DURATION_MS,
  INK_END_MARGIN_PX,
  INK_LOBE_SPREAD_RATIO,
  inkEndRadius,
  runThemeTransition,
} from '../themeTransition';
import {
  flushMicrotasks,
  installMatchMedia,
  installViewTransitionFakes,
  nextFrames,
  type MatchMediaFake,
  type ViewTransitionFakes,
} from './viewTransitionFakes';

const root = document.documentElement;
const NEW_ROOT = '::view-transition-new(root)';

// Vitest runs in Node: watch its unhandled-rejection hook (the app tsconfig has no Node types).
type RejectionListener = (reason: unknown) => void;
const nodeProcess = (globalThis as unknown as {
  process: { on(event: string, listener: RejectionListener): void; off(event: string, listener: RejectionListener): void };
}).process;

describe('runThemeTransition (ink spread)', () => {
  let vt: ViewTransitionFakes;
  let media: MatchMediaFake;

  beforeEach(() => {
    root.removeAttribute('data-theme');
    root.removeAttribute('data-theme-transition');
    root.removeAttribute('data-theme-switching');
    vt = installViewTransitionFakes();
    media = installMatchMedia(false);
  });

  afterEach(async () => {
    for (const transition of vt.transitions) transition.finish();
    await flushMicrotasks();
    vt.restore();
    media.restore();
    vi.restoreAllMocks();
  });

  it('spreads ink on ::view-transition-new(root) from the given origin', async () => {
    const apply = vi.fn(() => root.setAttribute('data-theme', 'ink'));
    const origin = { x: 1100, y: 32 };
    const done = runThemeTransition(apply, { origin });

    expect(vt.start).toHaveBeenCalledTimes(1);
    expect(root.getAttribute('data-theme-transition')).toBe('ink-spread');
    expect(root.hasAttribute('data-theme-switching')).toBe(true);
    expect(apply).not.toHaveBeenCalled();

    await flushMicrotasks();
    expect(apply).toHaveBeenCalledTimes(1);
    expect(root.getAttribute('data-theme')).toBe('ink');

    vt.transitions[0].settle();
    await flushMicrotasks();
    expect(vt.animate).toHaveBeenCalledTimes(2);
    const radius = inkEndRadius(origin, { width: window.innerWidth, height: window.innerHeight });
    const [[coreFrames, coreTiming], [lobeFrames, lobeTiming]] = vt.animate.mock.calls;
    for (const timing of [coreTiming, lobeTiming]) {
      expect(timing.pseudoElement).toBe(NEW_ROOT);
      expect(timing.duration).toBe(INK_DURATION_MS);
      expect(timing.fill).toBe('both');
      expect(Number(timing.duration)).toBeGreaterThanOrEqual(400);
      expect(Number(timing.duration)).toBeLessThanOrEqual(650);
    }
    expect(coreTiming.easing).not.toBe(lobeTiming.easing);
    expect(coreFrames).toEqual([
      { '--ink-r': '0px', '--ink-x': '1100px', '--ink-y': '32px' },
      { '--ink-r': `${radius}px`, '--ink-x': '1100px', '--ink-y': '32px' },
    ]);
    expect(lobeFrames).toEqual([
      { '--ink-s': '0px', '--ink-x': '1100px', '--ink-y': '32px' },
      { '--ink-s': `${radius * INK_LOBE_SPREAD_RATIO}px`, '--ink-x': '1100px', '--ink-y': '32px' },
    ]);

    vt.transitions[0].finish();
    await done;
    expect(root.hasAttribute('data-theme-transition')).toBe(false);
    expect(root.hasAttribute('data-theme-switching')).toBe(false);
  });

  it('starts from the viewport center without an origin', async () => {
    void runThemeTransition(() => undefined);
    await flushMicrotasks();
    vt.transitions[0].settle();
    await flushMicrotasks();
    const [[frames]] = vt.animate.mock.calls;
    expect(frames[0]).toMatchObject({ '--ink-x': `${window.innerWidth / 2}px`, '--ink-y': `${window.innerHeight / 2}px` });
  });

  it('sizes the end radius so the solid core passes the farthest corner', () => {
    const radius = inkEndRadius({ x: 0, y: 0 }, { width: 300, height: 400 });
    expect(radius).toBeCloseTo(500 / INK_CORE_RATIO + INK_END_MARGIN_PX);
    expect(radius * INK_CORE_RATIO).toBeGreaterThan(500);
    expect(inkEndRadius({ x: 150, y: 200 }, { width: 300, height: 400 })).toBeCloseTo(
      250 / INK_CORE_RATIO + INK_END_MARGIN_PX,
    );
  });

  it.each([
    ['prefers-reduced-motion: reduce', () => { media.reducedMotion = true; }],
    ['no View Transitions', () => { Reflect.deleteProperty(document, 'startViewTransition'); }],
    ['no @property support (CSSPropertyRule)', () => { Reflect.deleteProperty(window, 'CSSPropertyRule'); }],
    ['a hidden document', () => { vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden'); }],
  ])('switches instantly with %s', async (_label, arrange) => {
    arrange();
    const apply = vi.fn(() => root.setAttribute('data-theme', 'ink'));
    const done = runThemeTransition(apply, { origin: { x: 10, y: 10 } });

    expect(apply).toHaveBeenCalledTimes(1);
    expect(root.getAttribute('data-theme')).toBe('ink');
    expect(vt.start).not.toHaveBeenCalled();
    expect(vt.animate).not.toHaveBeenCalled();
    expect(root.hasAttribute('data-theme-transition')).toBe(false);
    expect(root.hasAttribute('data-theme-switching')).toBe(true);
    await done;
    await nextFrames();
    expect(root.hasAttribute('data-theme-switching')).toBe(false);
  });

  it('falls back to an instant switch when startViewTransition throws', async () => {
    vt.start.mockImplementationOnce(() => {
      throw new DOMException('Invalid state', 'InvalidStateError');
    });
    const apply = vi.fn(() => root.setAttribute('data-theme', 'ink'));
    await runThemeTransition(apply);
    expect(apply).toHaveBeenCalledTimes(1);
    expect(root.hasAttribute('data-theme-transition')).toBe(false);
  });

  it('skips the running transition on rapid toggles, ends on the last value and leaks no rejection', async () => {
    const unhandled = vi.fn();
    nodeProcess.on('unhandledRejection', unhandled);
    try {
      let target = 'light';
      const values = ['ink', 'light', 'ink', 'light', 'ink'];
      const pending = values.map((value) => {
        target = value;
        return runThemeTransition(() => root.setAttribute('data-theme', target));
      });

      expect(vt.start).toHaveBeenCalledTimes(5);
      vt.transitions.slice(0, 4).forEach((transition) => {
        expect(transition.skipTransition).toHaveBeenCalledTimes(1);
      });
      expect(vt.transitions[4].skipTransition).not.toHaveBeenCalled();

      await Promise.all(pending.slice(0, 4));
      await flushMicrotasks();
      expect(root.getAttribute('data-theme')).toBe('ink');
      // Earlier transitions finished, but the newest one still owns the attributes.
      expect(root.getAttribute('data-theme-transition')).toBe('ink-spread');
      expect(root.hasAttribute('data-theme-switching')).toBe(true);

      vt.transitions[4].settle();
      vt.transitions[4].finish();
      await pending[4];
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(root.hasAttribute('data-theme-transition')).toBe(false);
      expect(root.hasAttribute('data-theme-switching')).toBe(false);
      expect(unhandled).not.toHaveBeenCalled();
    } finally {
      nodeProcess.off('unhandledRejection', unhandled);
    }
  });
});
