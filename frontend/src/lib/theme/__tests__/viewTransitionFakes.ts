import { vi, type Mock } from 'vitest';

/** A controllable stand-in for the ViewTransition that document.startViewTransition returns. */
export interface FakeTransition {
  ready: Promise<void>;
  finished: Promise<void>;
  updateCallbackDone: Promise<void>;
  skipTransition: Mock<() => void>;
  /** Pseudo-elements exist: resolves `ready`. */
  settle(): void;
  /** Animations ended: resolves `finished`. */
  finish(): void;
}

export interface ViewTransitionFakes {
  start: Mock<(update: () => void) => FakeTransition>;
  transitions: FakeTransition[];
  animate: Mock<(keyframes: Keyframe[], options: KeyframeAnimationOptions) => Animation>;
  restore(): void;
}

/**
 * Installs document.startViewTransition, window.CSSPropertyRule and documentElement.animate,
 * none of which jsdom implements. Like browsers, the update callback runs asynchronously, and
 * skipping rejects `ready` with an AbortError and resolves `finished` once the update ran.
 */
export function installViewTransitionFakes(): ViewTransitionFakes {
  const transitions: FakeTransition[] = [];
  const start = vi.fn((update: () => void) => {
    let resolveReady!: () => void;
    let rejectReady!: (reason: unknown) => void;
    let resolveFinished!: () => void;
    const ready = new Promise<void>((resolve, reject) => {
      resolveReady = resolve;
      rejectReady = reject;
    });
    const updateCallbackDone = Promise.resolve().then(update);
    const finished = new Promise<void>((resolve) => {
      resolveFinished = resolve;
    });
    const transition: FakeTransition = {
      ready,
      finished,
      updateCallbackDone,
      skipTransition: vi.fn(() => {
        rejectReady(new DOMException('Transition was skipped', 'AbortError'));
        void updateCallbackDone.then(resolveFinished);
      }),
      settle: () => resolveReady(),
      finish: () => {
        void updateCallbackDone.then(resolveFinished);
      },
    };
    transitions.push(transition);
    return transition;
  });
  const animate = vi.fn<(keyframes: Keyframe[], options: KeyframeAnimationOptions) => Animation>(
    () => ({}) as Animation,
  );
  Object.defineProperty(document, 'startViewTransition', { configurable: true, writable: true, value: start });
  Object.defineProperty(window, 'CSSPropertyRule', { configurable: true, writable: true, value: class CSSPropertyRule {} });
  Object.defineProperty(document.documentElement, 'animate', { configurable: true, writable: true, value: animate });
  return {
    start,
    transitions,
    animate,
    restore() {
      Reflect.deleteProperty(document, 'startViewTransition');
      Reflect.deleteProperty(window, 'CSSPropertyRule');
      Reflect.deleteProperty(document.documentElement, 'animate');
    },
  };
}

/** Lets queued microtasks (update callbacks, promise handlers) run. */
export async function flushMicrotasks(rounds = 5): Promise<void> {
  for (let i = 0; i < rounds; i += 1) await Promise.resolve();
}

/** Waits until two animation frames have passed, so the instant path has cleared its attribute. */
export async function nextFrames(count = 3): Promise<void> {
  for (let i = 0; i < count; i += 1) {
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  }
}

type MediaListener = (event: MediaQueryListEvent) => void;

export interface MatchMediaFake {
  setDark(dark: boolean): void;
  reducedMotion: boolean;
  darkListeners: Set<MediaListener>;
  restore(): void;
}

/** A matchMedia stub with a live `(prefers-color-scheme: dark)` query and a reduced-motion switch. */
export function installMatchMedia(initialDark = false): MatchMediaFake {
  const original = window.matchMedia;
  let dark_ = initialDark;
  const state: MatchMediaFake = {
    reducedMotion: false,
    darkListeners: new Set<MediaListener>(),
    setDark(dark: boolean) {
      dark_ = dark;
      for (const listener of [...state.darkListeners]) listener({ matches: dark } as MediaQueryListEvent);
    },
    restore() {
      window.matchMedia = original;
    },
  };
  window.matchMedia = vi.fn((query: string) => {
    const isDark = query === '(prefers-color-scheme: dark)';
    return {
      get matches() {
        if (isDark) return dark_;
        return query === '(prefers-reduced-motion: reduce)' ? state.reducedMotion : false;
      },
      media: query,
      onchange: null,
      addEventListener: (_type: string, listener: MediaListener) => {
        if (isDark) state.darkListeners.add(listener);
      },
      removeEventListener: (_type: string, listener: MediaListener) => {
        if (isDark) state.darkListeners.delete(listener);
      },
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(() => true),
    } as unknown as MediaQueryList;
  }) as unknown as typeof window.matchMedia;
  return state;
}
