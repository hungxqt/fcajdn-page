import { flushSync } from 'react-dom';

/** Viewport point the ink spreads from, in CSS pixels. */
export interface ThemeTransitionOrigin {
  x: number;
  y: number;
}

export interface ThemeTransitionOptions {
  /** Defaults to the viewport center. */
  origin?: ThemeTransitionOrigin;
}

/** Ink-spread duration (plan D9: 400-650ms). */
export const INK_DURATION_MS = 560;
/** The core blot is solid up to this share of --ink-r and feathers out to --ink-r (theme-transition.css). */
export const INK_CORE_RATIO = 0.9;
/** Extra end radius so the feathered edge has left the farthest corner when the spread ends. */
export const INK_END_MARGIN_PX = 24;
/** --ink-s, which places and sizes the six edge lobes, ends at this share of the end radius. */
export const INK_LOBE_SPREAD_RATIO = 1;
/**
 * Near-linear radius growth: the visible front keeps moving for most of the duration instead
 * of covering the page in the first fifth. The lobes start behind the core and overtake it,
 * so the edge turns uneven as the ink spreads.
 */
export const INK_CORE_EASING = 'cubic-bezier(0.2, 0.1, 0.8, 0.8)';
export const INK_LOBE_EASING = 'cubic-bezier(0.25, 0.08, 0.75, 0.88)';

const NEW_ROOT_PSEUDO = '::view-transition-new(root)';

/** End radius of the core: its solid part reaches the farthest viewport corner, plus a margin. */
export function inkEndRadius(
  origin: ThemeTransitionOrigin,
  viewport: { width: number; height: number },
): number {
  const dx = Math.max(Math.abs(origin.x), Math.abs(viewport.width - origin.x));
  const dy = Math.max(Math.abs(origin.y), Math.abs(viewport.height - origin.y));
  return Math.hypot(dx, dy) / INK_CORE_RATIO + INK_END_MARGIN_PX;
}

let generation = 0;
let active: ViewTransition | null = null;
let switchToken = 0;

function prefersReducedMotion(): boolean {
  if (typeof window.matchMedia !== 'function') return false;
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch {
    return false;
  }
}

function canSpreadInk(): boolean {
  return (
    typeof document.startViewTransition === 'function' &&
    'CSSPropertyRule' in window &&
    !prefersReducedMotion() &&
    document.visibilityState === 'visible'
  );
}

function holdTransitions(): number {
  switchToken += 1;
  document.documentElement.setAttribute('data-theme-switching', '');
  return switchToken;
}

function releaseTransitions(token: number): void {
  if (token === switchToken) document.documentElement.removeAttribute('data-theme-switching');
}

/**
 * Swap the theme with no animation. CSS color transitions stay off for two frames
 * (`data-theme-switching`), so 150ms hover transitions do not stagger the swap.
 */
export function applyThemeInstantly(apply: () => void): void {
  const token = holdTransitions();
  try {
    apply();
  } finally {
    requestAnimationFrame(() => requestAnimationFrame(() => releaseTransitions(token)));
  }
}

function spreadInk(origin: ThemeTransitionOrigin, radius: number): void {
  const root = document.documentElement;
  const x = `${origin.x}px`;
  const y = `${origin.y}px`;
  const timing = { duration: INK_DURATION_MS, fill: 'both', pseudoElement: NEW_ROOT_PSEUDO } as const;
  root.animate(
    [
      { '--ink-r': '0px', '--ink-x': x, '--ink-y': y },
      { '--ink-r': `${radius}px`, '--ink-x': x, '--ink-y': y },
    ],
    { ...timing, easing: INK_CORE_EASING },
  );
  root.animate(
    [
      { '--ink-s': '0px', '--ink-x': x, '--ink-y': y },
      { '--ink-s': `${radius * INK_LOBE_SPREAD_RATIO}px`, '--ink-x': x, '--ink-y': y },
    ],
    { ...timing, easing: INK_LOBE_EASING },
  );
}

/**
 * Apply a user-chosen theme with the ink spread from `origin` (plan D9). Falls back to an
 * instant swap without View Transitions, without `@property` support (`CSSPropertyRule`),
 * under `prefers-reduced-motion: reduce` or while the page is hidden. A new call skips the
 * running transition; its DOM update still runs, so the last call always wins.
 */
export function runThemeTransition(
  apply: () => void,
  options: ThemeTransitionOptions = {},
): Promise<void> {
  if (!canSpreadInk()) {
    applyThemeInstantly(apply);
    return Promise.resolve();
  }

  const root = document.documentElement;
  const viewport = { width: window.innerWidth, height: window.innerHeight };
  const origin = options.origin ?? { x: viewport.width / 2, y: viewport.height / 2 };
  const radius = inkEndRadius(origin, viewport);
  generation += 1;
  const current = generation;
  active?.skipTransition();
  root.setAttribute('data-theme-transition', 'ink-spread');
  const token = holdTransitions();

  const cleanup = () => {
    if (current !== generation) return;
    active = null;
    root.removeAttribute('data-theme-transition');
    releaseTransitions(token);
  };

  let transition: ViewTransition;
  try {
    transition = document.startViewTransition(() => {
      flushSync(apply);
    });
  } catch {
    cleanup();
    applyThemeInstantly(apply);
    return Promise.resolve();
  }
  active = transition;
  transition.updateCallbackDone.catch(() => undefined);
  transition.ready.then(() => spreadInk(origin, radius)).catch(() => undefined);
  return transition.finished.catch(() => undefined).finally(cleanup);
}
