import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { CapacityMeter } from './CapacityMeter';

afterEach(cleanup);

function meter(capacity: number, seatsRemaining: number | null, registeredCount: number | null = null) {
  return render(
    <CapacityMeter event={{ capacity, seats_remaining: seatsRemaining, registered_count: registeredCount }} />,
  );
}

describe('CapacityMeter', () => {
  it('shows spots remaining with a bar of the share taken, and nothing else, to the public', () => {
    const { container } = meter(120, 75);
    expect(screen.getByText('Spots remaining').nextElementSibling).toHaveTextContent('75');
    const bar = screen.getByRole('progressbar', { name: 'Spots taken' });
    expect(bar).toHaveAttribute('max', '120');
    expect(bar).toHaveAttribute('value', '45');
    expect(bar).toHaveAttribute('aria-valuetext', '45 of 120');
    expect(container.querySelector('[data-slot="spots-remaining"]')).toHaveAttribute('data-state', 'available');
    expect(screen.queryByText(/Event capacity|Confirmed attendees|%/)).toBeNull();
  });

  it('warns when nine in ten spots are taken', () => {
    const { container } = meter(120, 12);
    expect(container.querySelector('[data-slot="spots-remaining"]')).toHaveAttribute('data-state', 'nearly-full');
    expect(screen.getByText('12')).toHaveClass('text-status-warning-text');
    expect(screen.getByRole('progressbar')).toHaveAttribute('value', '108');
  });

  it('says fully booked with a full bar when no spot is left, including approvals above the capacity', () => {
    for (const confirmed of [40, 42]) {
      const { container, unmount } = meter(40, 0, confirmed);
      expect(screen.getByText('Fully booked')).toBeInTheDocument();
      expect(screen.queryByText('Spots remaining')).toBeNull();
      expect(screen.getByRole('progressbar')).toHaveAttribute('value', '40');
      expect(container.querySelector('[data-slot="spots-remaining"]')).toHaveAttribute('data-state', 'full');
      expect(screen.queryByText('Confirmed attendance is above the event capacity.') !== null).toBe(confirmed > 40);
      unmount();
    }
  });

  it('adds the capacity and confirmed attendees for admins above the same row', () => {
    meter(120, 40, 80);
    expect(screen.getAllByRole('term').map((node) => node.textContent)).toEqual(['Event capacity', 'Confirmed attendees']);
    expect(screen.getAllByRole('definition').map((node) => node.textContent)).toEqual(['120', '80']);
    expect(screen.getByText('Spots remaining').nextElementSibling).toHaveTextContent('40');
  });

  it('renders nothing without seat data', () => {
    const { container } = meter(120, null);
    expect(container).toBeEmptyDOMElement();
  });
});
