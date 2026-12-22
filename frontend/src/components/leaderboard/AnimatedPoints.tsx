import { useEffect, useState } from 'react';

const DEFAULT_COUNTER_MS = 600;

function prefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

/** Reads `--motion-counter` (tokens.json `motion.counter`), falling back to 600 ms. */
function counterDurationMs(): number {
  if (typeof window === 'undefined' || typeof getComputedStyle !== 'function') {
    return DEFAULT_COUNTER_MS;
  }
  const raw = getComputedStyle(document.documentElement).getPropertyValue('--motion-counter').trim();
  const match = /^(\d+(?:\.\d+)?)(ms|s)$/.exec(raw);
  if (!match) return DEFAULT_COUNTER_MS;
  const value = Number(match[1]);
  return match[2] === 's' ? value * 1000 : value;
}

export interface AnimatedPointsProps {
  value: number;
  /** Count up from 0 once on mount (ADR-056 motion 2). Ignored under reduced motion. */
  animate?: boolean;
  className?: string;
}

/**
 * A points total. The visible digits are `aria-hidden`; a visually hidden span holds the final
 * value from the first render, so screen readers never hear the intermediate numbers.
 */
export function AnimatedPoints({ value, animate = false, className }: AnimatedPointsProps) {
  const [counting, setCounting] = useState(() => animate && value > 0 && !prefersReducedMotion());
  const [display, setDisplay] = useState(0);

  useEffect(() => {
    if (!counting) return undefined;
    const duration = counterDurationMs();
    let frame = 0;
    let startedAt: number | null = null;
    const tick = (now: number) => {
      if (startedAt === null) startedAt = now;
      const progress = duration > 0 ? Math.min(1, (now - startedAt) / duration) : 1;
      const eased = 1 - (1 - progress) ** 3;
      setDisplay(Math.round(value * eased));
      if (progress < 1) {
        frame = window.requestAnimationFrame(tick);
      } else {
        setCounting(false);
      }
    };
    frame = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(frame);
  }, [counting, value]);

  const shown = counting ? display : value;

  return (
    <span className={className}>
      <span aria-hidden="true" data-slot="animated-points-digits" className="tabular-nums">
        {shown.toLocaleString('en-US')}
      </span>
      <span className="sr-only">{value.toLocaleString('en-US')}</span>
    </span>
  );
}
