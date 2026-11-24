import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { eventWindow, mockMyEventsApi, registration, submission } from '../../test/myEventsFixtures';
import { MyEventsPage } from './MyEventsPage';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function renderPage(path = '/me') {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <MyEventsPage />
    </MemoryRouter>,
  );
}

const pending = eventWindow('pending-ev', 48);
const registered = eventWindow('registered-ev', 24);
const cancelled = eventWindow('cancelled-ev', 72);
const converted = eventWindow('converted-ev', 96);
const past = eventWindow('past-ev', -72);

function fixture() {
  return {
    registrations: [
      registration('r-pending', pending),
      registration('r-registered', registered, { status: 'registered', effective_status: 'registered', registered_at: '2026-11-03T00:00:00Z' }),
      registration('r-cancelled', cancelled, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'withdrawn', cancelled_at: '2026-11-04T00:00:00Z' }),
      registration('r-converted', converted, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'converted_to_speaker', cancelled_at: '2026-11-04T00:00:00Z' }),
      registration('r-past', past, { status: 'registered', effective_status: 'registered', registered_at: '2026-10-03T00:00:00Z' }),
    ],
    submissions: [submission('s-converted', converted, { status: 'approved', effective_status: 'approved' })],
  };
}

function cardOf(title: string): HTMLElement {
  return screen.getByRole('link', { name: title }).closest('article') as HTMLElement;
}

describe('MyEventsPage', () => {
  it('shows one card per upcoming event, with no hero and no upcoming-ticket banner', async () => {
    const { calls } = mockMyEventsApi(fixture());
    renderPage();
    expect(await screen.findByRole('heading', { level: 1, name: 'My events' })).toBeInTheDocument();
    const cards = await screen.findAllByRole('article');
    expect(cards).toHaveLength(4);
    expect(cards.map((card) => within(card).getByRole('heading', { level: 3 }).textContent)).toEqual([
      'Event registered-ev',
      'Event pending-ev',
      'Event cancelled-ev',
      'Event converted-ev',
    ]);
    expect(screen.queryByRole('complementary', { name: 'Upcoming ticket' })).toBeNull();
    expect(screen.queryByLabelText('Event ticket')).toBeNull();
    expect(screen.queryByRole('img', { name: /Ticket QR code/ })).toBeNull();
    // The list never loads a ticket.
    expect(calls.some((call) => call.path.endsWith('/ticket'))).toBe(false);
  });

  it('shows the attendee status as text on each card and opens the event view', async () => {
    mockMyEventsApi(fixture());
    renderPage();
    await screen.findAllByRole('article');
    const registeredCard = cardOf('Event registered-ev');
    expect(within(registeredCard).getByText('Registered')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Event registered-ev' })).toHaveAttribute('href', '/me/events/registered-ev');
    expect(within(registeredCard).getByRole('link', { name: /Show ticket/ })).toHaveAttribute('href', '/me/events/registered-ev#ticket');

    const pendingCard = cardOf('Event pending-ev');
    expect(within(pendingCard).getByText('Pending review')).toBeInTheDocument();
    expect(within(pendingCard).queryByRole('link', { name: /Show ticket/ })).toBeNull();

    const cancelledCard = cardOf('Event cancelled-ev');
    expect(within(cancelledCard).getByText('Canceled')).toBeInTheDocument();
    expect(within(cancelledCard).queryByRole('link', { name: /Show ticket/ })).toBeNull();
  });

  it('INV-08: a rejected-before-finalize application arrives as pending and is shown as pending', async () => {
    mockMyEventsApi({
      registrations: [registration('r-masked', pending, { status: 'pending', effective_status: 'pending' })],
    });
    renderPage();
    await screen.findAllByRole('article');
    const card = cardOf('Event pending-ev');
    expect(within(card).getByText('Pending review')).toBeInTheDocument();
    expect(card).not.toHaveTextContent(/Not selected|Rejected/);
  });

  it('folds a converted attendee row into the speaker chip, with a manage link and no cancelled entry', async () => {
    mockMyEventsApi(fixture());
    renderPage();
    await screen.findAllByRole('article');
    const card = cardOf('Event converted-ev');
    expect(within(card).getByText('Speaker: Approved - replaces attendee registration')).toBeInTheDocument();
    expect(within(card).queryByText('Canceled')).toBeNull();
    expect(within(card).getByRole('link', { name: /Manage proposal and slides/ })).toHaveAttribute('href', '/me/submissions/s-converted');
    // One card for the event even though it has an attendee row and a speaker row.
    expect(screen.getAllByRole('link', { name: 'Event converted-ev' })).toHaveLength(1);
  });

  it('shows an attendee and a speaker entry of the same event on one card', async () => {
    mockMyEventsApi({
      registrations: [registration('r1', pending, { status: 'registered', effective_status: 'registered' })],
      submissions: [submission('s1', pending)],
    });
    renderPage();
    await screen.findAllByRole('article');
    const card = cardOf('Event pending-ev');
    expect(within(card).getByText('Registered')).toBeInTheDocument();
    expect(within(card).getByText('Speaker: Pending review')).toBeInTheDocument();
    expect(screen.getAllByRole('article')).toHaveLength(1);
  });

  it('moves ended events to the Past tab', async () => {
    const user = userEvent.setup();
    mockMyEventsApi(fixture());
    renderPage();
    await screen.findAllByRole('article');
    expect(screen.queryByRole('link', { name: 'Event past-ev' })).toBeNull();
    await user.click(screen.getByRole('tab', { name: /Past/ }));
    await screen.findByRole('link', { name: 'Event past-ev' });
    const pastCard = cardOf('Event past-ev');
    expect(pastCard).toHaveAttribute('data-phase', 'past');
    expect(screen.getAllByRole('article')).toHaveLength(1);
    // A past registered ticket no longer offers "Show ticket".
    expect(within(pastCard).queryByRole('link', { name: /Show ticket/ })).toBeNull();
  });

  it('opens on the Past tab for ?tab=past', async () => {
    mockMyEventsApi(fixture());
    renderPage('/me?tab=past');
    expect(await screen.findByRole('link', { name: 'Event past-ev' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Past/ })).toHaveAttribute('aria-selected', 'true');
  });

  it('shows empty states with a way to browse events', async () => {
    mockMyEventsApi({});
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByText('No upcoming events')).toBeInTheDocument();
    const browse = screen.getAllByRole('link', { name: 'Browse events' });
    expect(browse.length).toBeGreaterThan(0);
    expect(browse.every((link) => link.getAttribute('href') === '/events')).toBe(true);
    await user.click(screen.getByRole('tab', { name: /Past/ }));
    expect(await screen.findByText('No past events yet')).toBeInTheDocument();
  });

  it('loads every page of the lists', async () => {
    const calls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      calls.push(`${url.pathname}?page=${url.searchParams.get('page')}`);
      if (url.pathname === '/api/v1/me/registrations') {
        const page = Number(url.searchParams.get('page'));
        const row = registration(`r${page}`, eventWindow(`ev${page}`, page * 10));
        return new Response(JSON.stringify({ data: [row], meta: { page, page_size: 100, total_pages: 2, total_items: 2 } }), { status: 200 });
      }
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 100, total_pages: 1, total_items: 0 } }), { status: 200 });
    });
    renderPage();
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(2));
    expect(calls).toContain('/api/v1/me/registrations?page=2');
  });

  it('shows an error with a retry when a list cannot be loaded', async () => {
    const user = userEvent.setup();
    let fail = true;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (fail && url.pathname === '/api/v1/me/registrations') return new Response(JSON.stringify({ error: 'bad_request' }), { status: 400 });
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 100, total_pages: 1, total_items: 0 } }), { status: 200 });
    });
    renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load your events');
    fail = false;
    await user.click(screen.getByRole('button', { name: /Try again/ }));
    expect(await screen.findByText('No upcoming events')).toBeInTheDocument();
  });

  it('has no account sidebar and keeps each tab label and count on one line', async () => {
    mockMyEventsApi(fixture());
    renderPage();
    await screen.findAllByRole('article');
    expect(screen.queryByRole('navigation', { name: 'Account' })).toBeNull();
    for (const [name, count] of [['Upcoming', '4'], ['Past', '1']]) {
      const tab = screen.getByRole('tab', { name: new RegExp(name) });
      const [label, badge] = Array.from(tab.children);
      expect(label).toHaveTextContent(name);
      expect(badge).toHaveTextContent(count);
      expect(tab.className).toMatch(/whitespace-nowrap/);
    }
  });

  it('puts the date and the time range of a card in separate elements', async () => {
    // Anchor at 02:00–04:00 UTC (09:00–11:00 AM GMT+7) so the card never crosses midnight in Vietnam time.
    const sameDayStart = new Date(Date.now() + 48 * 3600_000);
    sameDayStart.setUTCHours(2, 0, 0, 0);
    const sameDayWindow = {
      ...pending,
      starts_at: sameDayStart.toISOString(),
      ends_at: new Date(sameDayStart.getTime() + 2 * 3600_000).toISOString(),
    };
    mockMyEventsApi({ registrations: [registration('r1', sameDayWindow)] });
    renderPage();
    await screen.findAllByRole('article');
    const card = cardOf('Event pending-ev');
    const date = card.querySelector('[data-slot="event-date"]') as HTMLElement;
    const time = card.querySelector('[data-slot="event-time"]') as HTMLElement;
    expect(date).not.toBe(time);
    expect(date.textContent).toMatch(/\d{4}$/);
    expect(time.textContent).toMatch(/^Time \d{2}:\d{2} [AP]M.\d{2}:\d{2} [AP]M.*GMT\+7$/);
    expect(date.contains(time)).toBe(false);
  });
});
