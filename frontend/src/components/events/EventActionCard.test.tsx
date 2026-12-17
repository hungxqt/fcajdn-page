import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { EventView } from '../../types/api';
import { eventTimeline } from '../../lib/eventLifecycle';
import { EventActionCard } from './EventActionCard';

const NOW = Date.parse('2027-12-01T00:00:00Z');

function makeEvent(location: EventView['location'], overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'event-1',
    title: 'FCAJ Da Nang',
    status: 'published',
    starts_at: '2027-12-11T02:00:00Z',
    ends_at: '2027-12-11T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location,
    capacity: 120,
    registered_count: null,
    seats_remaining: null,
    registration_opens_at: null,
    registration_closes_at: '2027-12-10T10:00:00Z',
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    viewer: null,
    ...overrides,
  } as unknown as EventView;
}

function renderCard(event: EventView, nowMs = NOW) {
  return render(
    <EventActionCard event={event} timeline={eventTimeline(event, nowMs)}>
      <span>actions</span>
    </EventActionCard>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'clipboard');
});

describe('EventActionCard', () => {
  it('lists date, Vietnam time with its offset, venue, capacity and the deadline without boxed times', () => {
    renderCard(makeEvent({ type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null }, { seats_remaining: 75 }));
    const card = document.querySelector('[data-slot="event-action-card"]') as HTMLElement;
    expect(within(card).getByRole('heading', { name: 'Event registration' })).toBeInTheDocument();
    expect(within(card).getByText('Saturday, December 11, 2027')).toBeInTheDocument();
    expect(within(card).getByText('9:00 AM – 1:00 PM (GMT+7)')).toBeInTheDocument();
    expect(within(card).getByText('Hall A')).toBeInTheDocument();
    expect(within(card).getByText('1 Bach Dang, Da Nang')).toBeInTheDocument();
    expect(within(card).getByText('Spots remaining').nextElementSibling).toHaveTextContent('75');
    expect(within(card).getByText('Registration closes December 10, 2027 at 5:00 PM')).toBeInTheDocument();
    expect(card.querySelector('.event-time-range')).toBeNull();
    expect(card.querySelector('.font-mono')).toBeNull();
  });

  it('offers View on map and an icon button that copies the address', async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    renderCard(makeEvent({ type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null }));
    const card = document.querySelector('[data-slot="event-action-card"]') as HTMLElement;
    const map = within(card).getByRole('link', { name: /View Hall A on map/ });
    expect(map).toHaveTextContent('View on map');
    expect(map).toHaveAttribute('href', 'https://www.google.com/maps/search/?api=1&query=Hall%20A%2C%201%20Bach%20Dang%2C%20Da%20Nang');
    expect(map).toHaveAttribute('target', '_blank');
    expect(map).toHaveAttribute('rel', 'noopener noreferrer');
    fireEvent.click(within(card).getByRole('button', { name: 'Copy address' }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('Hall A, 1 Bach Dang, Da Nang'));
    expect(await within(card).findByText('Address copied.')).toBeInTheDocument();
    expect(within(card).getByRole('button', { name: 'Address copied' })).toBeInTheDocument();
  });

  it.each([null, '  '])('shows a venue-name-only location without address actions (%j)', (address) => {
    renderCard(makeEvent({ type: 'hybrid', venue_name: 'Da Nang', venue_address: address, online_url: null }));
    expect(screen.getByText('Da Nang')).toBeInTheDocument();
    expect(screen.getByText('Address unavailable.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /on map/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Copy address' })).toBeNull();
  });

  it('shows no venue actions for an online event or an event without a venue', () => {
    const online = renderCard(makeEvent({ type: 'online', venue_name: null, venue_address: null, online_url: null }));
    expect(screen.queryByRole('link', { name: /on map/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Copy address' })).toBeNull();
    expect(screen.getByText('Meeting link available to approved participants when provided.')).toBeInTheDocument();
    online.unmount();
    renderCard(makeEvent({ type: 'in_person', venue_name: null, venue_address: null, online_url: null }));
    expect(screen.getByText('Address unavailable.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /on map/ })).toBeNull();
  });

  it('shows the joining link to confirmed attendees only, even if the payload carries it', () => {
    const link = 'https://meet.example.com/x';
    const location = { type: 'hybrid' as const, venue_name: 'Hall B', venue_address: '2 Tran Phu', online_url: link };
    const guest = renderCard(makeEvent(location));
    expect(screen.queryByRole('link', { name: /Online event link/ })).toBeNull();
    expect(screen.getByText('Meeting link available to approved participants when provided.')).toBeInTheDocument();
    guest.unmount();

    renderCard(makeEvent(location, {
      viewer: { can_manage: false, attendee_participation: { type: 'attendee', status: 'registered' } } as unknown as EventView['viewer'],
    }));
    expect(screen.getByRole('link', { name: /Online event link/ })).toHaveAttribute('href', link);
    expect(screen.getByRole('link', { name: /View Hall B on map/ })).toHaveAttribute(
      'href',
      'https://www.google.com/maps/search/?api=1&query=Hall%20B%2C%202%20Tran%20Phu',
    );
  });

  it('shows "Event details" without registration, capacity or venue actions once the event is over', () => {
    const event = makeEvent(
      { type: 'in_person', venue_name: 'Da Nang', venue_address: '14 - 16 Nguyen Huu Thong', online_url: null },
      { status: 'completed' },
    );
    renderCard(event, Date.parse('2027-12-12T00:00:00Z'));
    const card = document.querySelector('[data-slot="event-action-card"]') as HTMLElement;
    expect(within(card).getByRole('heading', { name: 'Event details' })).toBeInTheDocument();
    expect(within(card).getByText('14 - 16 Nguyen Huu Thong')).toBeInTheDocument();
    expect(within(card).queryByRole('link', { name: /on map/ })).toBeNull();
    expect(within(card).queryByRole('button', { name: 'Copy address' })).toBeNull();
    expect(within(card).queryByText(/Registration closes|Spots remaining|Fully booked/)).toBeNull();
  });

  it('shows spots remaining only while registration has not closed', () => {
    const online = { type: 'online' as const, venue_name: null, venue_address: null, online_url: null };
    const open = renderCard(makeEvent(online, { seats_remaining: 12 }));
    expect(screen.getByText('Spots remaining').nextElementSibling).toHaveTextContent('12');
    open.unmount();

    // The deadline has passed: no count that could suggest a seat is still on offer.
    const closed = renderCard(makeEvent(online, { seats_remaining: 12 }), Date.parse('2027-12-10T12:00:00Z'));
    expect(screen.queryByText(/Spots remaining|Fully booked/)).toBeNull();
    expect(screen.queryByRole('progressbar')).toBeNull();
    closed.unmount();

    // No seat data from the backend: the row is left out instead of showing an empty one.
    const none = renderCard(makeEvent(online));
    expect(screen.queryByText(/Spots remaining|Fully booked/)).toBeNull();
    none.unmount();

    // Admins keep their numbers after the deadline, until the event starts.
    const admin = makeEvent(online, { registered_count: 80, seats_remaining: 40 });
    const adminClosed = renderCard(admin, Date.parse('2027-12-10T12:00:00Z'));
    expect(screen.getByText('Confirmed attendees')).toBeInTheDocument();
    expect(screen.getByText('Spots remaining').nextElementSibling).toHaveTextContent('40');
    adminClosed.unmount();
    renderCard(admin, Date.parse('2027-12-11T03:00:00Z'));
    expect(screen.queryByText(/Spots remaining|Confirmed attendees/)).toBeNull();
  });

  it('states when registration opens before it is open', () => {
    renderCard(makeEvent(
      { type: 'online', venue_name: null, venue_address: null, online_url: null },
      { registration_opens_at: '2027-12-05T02:00:00Z' },
    ));
    expect(screen.getByText('Registration opens December 5, 2027 at 9:00 AM')).toBeInTheDocument();
    expect(screen.getByText('Registration closes December 10, 2027 at 5:00 PM')).toBeInTheDocument();
  });
});
