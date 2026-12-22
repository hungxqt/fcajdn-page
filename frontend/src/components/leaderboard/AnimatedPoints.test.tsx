import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render } from '@testing-library/react';
import { AnimatedPoints } from './AnimatedPoints';

function mockReducedMotion(reduce: boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: vi.fn((query: string) => ({
      matches: reduce && query.includes('reduce'),
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
}

describe('AnimatedPoints', () => {
  let frames: FrameRequestCallback[];

  beforeEach(() => {
    frames = [];
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      frames.push(cb);
      return frames.length;
    });
    vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => undefined);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    Reflect.deleteProperty(window, 'matchMedia');
  });

  it('keeps the real value in the accessibility tree from the first render while counting', () => {
    mockReducedMotion(false);
    const { container } = render(<AnimatedPoints value={140} animate />);
    const digits = container.querySelector('[data-slot="animated-points-digits"]') as HTMLElement;
    expect(digits).toHaveAttribute('aria-hidden', 'true');
    expect(digits).toHaveTextContent('0');
    expect(container.querySelector('.sr-only')).toHaveTextContent('140');
    expect(frames.length).toBeGreaterThan(0);

    act(() => {
      frames.shift()?.(1000);
    });
    act(() => {
      frames.shift()?.(1000 + 700);
    });
    expect(digits).toHaveTextContent('140');
    expect(container.querySelector('.sr-only')).toHaveTextContent('140');
  });

  it('renders the final value at once and never animates under reduced motion', () => {
    mockReducedMotion(true);
    const { container } = render(<AnimatedPoints value={140} animate />);
    expect(container.querySelector('[data-slot="animated-points-digits"]')).toHaveTextContent('140');
    expect(frames).toHaveLength(0);
  });

  it('does not animate without the animate flag', () => {
    mockReducedMotion(false);
    const { container } = render(<AnimatedPoints value={1234} />);
    expect(container.querySelector('[data-slot="animated-points-digits"]')).toHaveTextContent('1,234');
    expect(frames).toHaveLength(0);
  });
});
