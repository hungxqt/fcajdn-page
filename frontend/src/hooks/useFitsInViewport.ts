import { useEffect, useState, type RefObject } from 'react';

function cssLengthPx(name: string, fallback: number): number {
  const raw = getComputedStyle(document.documentElement).getPropertyValue(name);
  const value = Number.parseFloat(raw);
  return Number.isFinite(value) ? value : fallback;
}

/**
 * Whether the element fits in the viewport below the sticky header with a gap above and below.
 * A sticky sidebar that is taller than the viewport would hide its last actions, so callers only
 * make it sticky while this returns `true`. Measured with `ResizeObserver`; `false` without it.
 */
export function useFitsInViewport(ref: RefObject<HTMLElement | null>): boolean {
  const [fits, setFits] = useState(false);

  useEffect(() => {
    const element = ref.current;
    if (!element || typeof window === 'undefined' || typeof ResizeObserver === 'undefined') return undefined;

    const measure = () => {
      const reserved = cssLengthPx('--layout-header-height', 64) + 2 * cssLengthPx('--spacing-7', 24);
      setFits(element.offsetHeight + reserved <= window.innerHeight);
    };
    // The observer reports the first size asynchronously, so no state is set during the effect.
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener('resize', measure);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [ref]);

  return fits;
}
