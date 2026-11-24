import { flushSync } from 'react-dom';

export interface ViewTransitionNavigateOptions {
  focusSelector?: string;
}

/**
 * Wraps a same-document SPA DOM/route update with `document.startViewTransition()`
 * when supported and when `prefers-reduced-motion` is not enabled.
 * Always routes focus after transition completion for keyboard/screen-reader accessibility.
 */
export function runWithViewTransition(
  updateDom: () => void,
  options?: ViewTransitionNavigateOptions,
): void {
  const focusSelector = options?.focusSelector ?? 'h1, main';
  const focusTarget = () => {
    const el = document.querySelector<HTMLElement>(focusSelector);
    if (!el) return;
    if (!el.hasAttribute('tabindex')) {
      el.setAttribute('tabindex', '-1');
    }
    el.focus({ preventScroll: true });
  };

  const reducedMotion =
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  const doc = typeof document !== 'undefined'
    ? (document as Document & {
        startViewTransition?: (cb: () => void) => { finished: Promise<void> };
      })
    : undefined;

  if (!doc?.startViewTransition || reducedMotion) {
    updateDom();
    if (options?.focusSelector) {
      queueMicrotask(focusTarget);
    }
    return;
  }

  try {
    const transition = doc.startViewTransition(() => {
      flushSync(() => {
        updateDom();
      });
    });
    if (options?.focusSelector) {
      void transition.finished.finally(focusTarget).catch(() => undefined);
    }
  } catch {
    updateDom();
    if (options?.focusSelector) {
      queueMicrotask(focusTarget);
    }
  }
}
