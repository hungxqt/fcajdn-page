import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { EventView } from '../../types/api';
import { EventActionCard } from './EventActionCard';

function makeEvent(location: EventView['location']): EventView {
  return {
    id: 'event-1',
    title: 'FCAJ Da Nang',
    status: 'published',
    starts_at: '2026-12-01T02:00:00Z',
    ends_at: '2026-12-01T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location,
    capacity: 120,
    seats_remaining: null,
    registration_opens_at: null,
    registration_closes_at: null,
    viewer: null,
  } as unknown as EventView;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'clipboard');
});

describe('EventActionCard venue actions (Vòng 2 #2, 3.1·5)', () => {
  it('offers Open in Maps and Copy address for an in-person venue', async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    render(
      <EventActionCard event={makeEvent({ type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null })}>
        <span>actions</span>
      </EventActionCard>,
    );
    const card = document.querySelector('[data-slot="event-action-card"]') as HTMLElement;
    expect(within(card).getByText('Hall A · 1 Bach Dang, Da Nang')).toBeInTheDocument();
    const map = within(card).getByRole('link', { name: /Open in Maps/ });
    expect(map).toHaveAttribute('href', 'https://www.google.com/maps/search/?api=1&query=Hall%20A%2C%201%20Bach%20Dang%2C%20Da%20Nang');
    expect(map).toHaveAttribute('target', '_blank');
    expect(map).toHaveAttribute('rel', 'noopener noreferrer');
    fireEvent.click(within(card).getByRole('button', { name: /Copy address/ }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('Hall A, 1 Bach Dang, Da Nang'));
    expect(await within(card).findByText('Address copied.')).toBeInTheDocument();
    // The capacity block is untouched.
    expect(card.querySelector('[data-slot="capacity-target"]')).not.toBeNull();
  });

  it.each([null, '  '])('shows a venue-name-only hybrid location without address actions (%j)', (address) => {
    render(
      <EventActionCard event={makeEvent({ type: 'hybrid', venue_name: 'Da Nang', venue_address: address, online_url: null })}>
        <span>actions</span>
      </EventActionCard>,
    );
    expect(screen.getByText('Da Nang')).toBeInTheDocument();
    expect(screen.getByText('Address unavailable.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open in Maps' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Copy address' })).not.toBeInTheDocument();
  });

  it('shows no venue actions for an online event or an event without a venue', () => {
    const online = render(
      <EventActionCard event={makeEvent({ type: 'online', venue_name: null, venue_address: null, online_url: null })}>
        <span>actions</span>
      </EventActionCard>,
    );
    expect(screen.queryByRole('link', { name: /Open in Maps/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Copy address/ })).toBeNull();
    expect(screen.getByText('Meeting link available to approved participants when provided.')).toBeInTheDocument();
    online.unmount();
    render(
      <EventActionCard event={makeEvent({ type: 'in_person', venue_name: null, venue_address: null, online_url: null })}>
        <span>actions</span>
      </EventActionCard>,
    );
    expect(screen.getByText('Address unavailable.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Open in Maps/ })).toBeNull();
  });

  it('uses "Event details" and hides registration window, capacity target, and venue buttons on completed events', () => {
    render(
      <EventActionCard
        event={{
          ...makeEvent({ type: 'in_person', venue_name: 'Da Nang', venue_address: '14 - 16 Nguyen Huu Thong', online_url: null }),
          status: 'completed',
          registration_opens_at: '2026-11-23T09:50:00Z',
          registration_closes_at: '2026-11-27T10:00:00Z',
        }}
      >
        {null}
      </EventActionCard>,
    );
    const card = document.querySelector('[data-slot="event-action-card"]') as HTMLElement;
    expect(within(card).getByRole('heading', { name: 'Event details' })).toBeInTheDocument();
    expect(within(card).queryByRole('heading', { name: 'Join event' })).toBeNull();
    expect(within(card).getByText('Da Nang · 14 - 16 Nguyen Huu Thong')).toBeInTheDocument();
    expect(within(card).queryByRole('link', { name: /Open in Maps/ })).toBeNull();
    expect(within(card).queryByRole('button', { name: /Copy address/ })).toBeNull();
    expect(card.querySelector('[data-slot="registration-window"]')).toBeNull();
    expect(card.querySelector('[data-slot="capacity-target"]')).toBeNull();
  });
});
