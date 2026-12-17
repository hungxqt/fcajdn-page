import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { CapacityMeter } from './CapacityMeter';

afterEach(cleanup);

describe('CapacityMeter', () => {
  it('shows only the event capacity when the payload carries no counts', () => {
    const { container } = render(<CapacityMeter event={{ capacity: 120, registered_count: null, seats_remaining: null }} />);
    expect(screen.getByText('Event capacity')).toBeInTheDocument();
    expect(screen.getByText('120')).toBeInTheDocument();
    expect(screen.queryByText(/Confirmed attendees|Spots remaining|Target capacity/)).toBeNull();
    expect(container.querySelector('progress')).toBeNull();
  });

  it('separates capacity, confirmed attendees and spots remaining, with a bar from real counts', () => {
    render(<CapacityMeter event={{ capacity: 120, registered_count: 45, seats_remaining: 75 }} />);
    expect(screen.getAllByRole('term').map((node) => node.textContent)).toEqual([
      'Event capacity',
      'Confirmed attendees',
      'Spots remaining',
    ]);
    expect(screen.getAllByRole('definition').map((node) => node.textContent)).toEqual(['120', '45', '75']);
    const bar = screen.getByRole('progressbar', { name: '45 of 120 spots confirmed' });
    expect(bar).toHaveAttribute('max', '120');
    expect(bar).toHaveAttribute('value', '45');
    expect(screen.queryByText(/above the event capacity/)).toBeNull();
  });

  it('caps the bar at the capacity and says when confirmed attendance is above it', () => {
    render(<CapacityMeter event={{ capacity: 40, registered_count: 42, seats_remaining: 0 }} />);
    expect(screen.getByRole('progressbar')).toHaveAttribute('value', '40');
    expect(screen.getByText('Confirmed attendance is above the event capacity.')).toBeInTheDocument();
  });
});
