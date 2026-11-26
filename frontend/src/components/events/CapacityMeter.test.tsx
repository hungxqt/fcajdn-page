import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { CapacityMeter } from './CapacityMeter';

describe('CapacityMeter (CAP-01)', () => {
  it('renders nothing while seats remain, so no seat numbers are exposed', () => {
    for (const [capacity, remaining] of [[50, 40], [50, 1], [10, 10]]) {
      const { container, unmount } = render(<CapacityMeter capacity={capacity} seatsRemaining={remaining} />);
      expect(container).toBeEmptyDOMElement();
      expect(container.querySelector('progress')).toBeNull();
      unmount();
    }
  });

  it('shows only "Full" when no seat is left, without counts or a progress bar', () => {
    for (const remaining of [0, -3]) {
      const { container, unmount } = render(<CapacityMeter capacity={50} seatsRemaining={remaining} />);
      expect(screen.getByText('Full')).toBeInTheDocument();
      expect(container.querySelector('progress')).toBeNull();
      expect(container.textContent).not.toMatch(/\d/);
      expect(container.querySelector('[aria-label]')).toBeNull();
      expect(screen.queryByText(/Registered|spots? left/)).toBeNull();
      unmount();
    }
  });
});
