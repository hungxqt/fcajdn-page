import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { eventWindow, mockMyEventsApi, registration, submission } from '../../test/myEventsFixtures';
import { MyEventsPage } from './MyEventsPage';

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function CurrentLocation() {
  return <output aria-label="Current query">{useLocation().search}</output>;
}

function renderPage(path = '/me') {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <MyEventsPage />
      <CurrentLocation />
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

  it.each(['timer', 'return to tab'])('expires an open pending application at event start (%s)', async (update) => {
    vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
    const startingSoon = eventWindow('clock-ev', 1 / 60);
    const { calls } = mockMyEventsApi({ registrations: [registration('reg-clock', startingSoon)] });
    await act(async () => { renderPage(); });

    const section = within(cardOf('Event clock-ev'));
    expect(section.getByText('Pending review')).toBeInTheDocument();
    const requestCount = calls.length;

    if (update === 'timer') {
      await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    } else {
      vi.setSystemTime(Date.parse(startingSoon.starts_at));
      fireEvent(document, new Event('visibilitychange'));
    }

    expect(section.getByText('Application expired')).toBeInTheDocument();
    expect(section.queryByText('Pending review')).not.toBeInTheDocument();
    expect(calls).toHaveLength(requestCount);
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
    const user = userEvent.setup();
    renderPage('/me?tab=past&source=account');
    expect(await screen.findByRole('link', { name: 'Event past-ev' })).toBeInTheDocument();
    const pastTab = screen.getByRole('tab', { name: /^Past\s*1$/ });
    expect(pastTab).toHaveAttribute('aria-selected', 'true');
    await user.click(screen.getByRole('tab', { name: /^Upcoming\s*4$/ }));
    expect(screen.getByLabelText('Current query')).toHaveTextContent(/^\?source=account$/);
    await user.click(pastTab);
    expect(new URLSearchParams(screen.getByLabelText('Current query').textContent ?? '').get('tab')).toBe('past');
    expect(screen.getByRole('link', { name: 'Browse events' })).toHaveAttribute('href', '/events');
  });

  it('shows empty states with a way to browse events', async () => {
    mockMyEventsApi({});
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByText('No upcoming events')).toBeInTheDocument();
    const upcomingPanel = screen.getByRole('tabpanel', { name: /^Upcoming\s*0$/ });
    const upcomingBrowse = screen.getByRole('link', { name: 'Browse events' });
    expect(upcomingPanel).toContainElement(upcomingBrowse);
    expect(upcomingBrowse).toHaveAttribute('href', '/events');
    await user.click(screen.getByRole('tab', { name: /^Past\s*0$/ }));
    expect(await screen.findByText('No past events yet')).toBeInTheDocument();
    const pastPanel = screen.getByRole('tabpanel', { name: /^Past\s*0$/ });
    const pastBrowse = screen.getByRole('link', { name: 'Browse events' });
    expect(pastPanel).toContainElement(pastBrowse);
    expect(pastBrowse).toHaveAttribute('href', '/events');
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

  describe('3.1·6: today pin', () => {
    /** An event of today (Vietnam time) that starts `startOffsetH` from now and has not ended. */
    function todayWindow(id: string, startOffsetH: number, durationH = 1) {
      return eventWindow(id, startOffsetH, durationH);
    }

    afterEach(() => {
      vi.useRealTimers();
    });

    it('pins a today event with an approved ticket first, labels it Today and links straight to the QR', async () => {
      // 10:00 in Vietnam: the event 13:00–14:00 today and the one tomorrow stay on their own days.
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date('2026-11-27T03:00:00Z'));
      const todayEv = todayWindow('today-ev', 3);
      const soonPending = todayWindow('soon-pending', 1);
      const tomorrow = eventWindow('tomorrow-ev', 24);
      mockMyEventsApi({
        registrations: [
          registration('r-tomorrow', tomorrow, { status: 'registered', effective_status: 'registered' }),
          registration('r-soon', soonPending),
          registration('r-today', todayEv, { status: 'registered', effective_status: 'registered' }),
        ],
      });
      renderPage();
      const cards = await screen.findAllByRole('article');
      expect(cards.map((card) => within(card).getByRole('heading', { level: 3 }).textContent)).toEqual([
        'Event today-ev',
        'Event soon-pending',
        'Event tomorrow-ev',
      ]);
      expect(cards[0]).toHaveAttribute('data-today', 'true');
      expect(within(cards[0]).getByText('Today')).toBeInTheDocument();
      expect(within(cards[0]).getByRole('link', { name: /Open QR ticket/ })).toHaveAttribute('href', '/me/events/today-ev#ticket');
      // A pending application of today is not pinned and gets no QR button.
      expect(cards[1]).not.toHaveAttribute('data-today');
      expect(within(cards[1]).queryByRole('link', { name: /Open QR ticket/ })).toBeNull();
      expect(within(cards[2]).queryByText('Today')).toBeNull();
    });

    it('pins the ticket of an approved speaker too', async () => {
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date('2026-11-27T03:00:00Z'));
      const todayEv = todayWindow('talk-ev', 2);
      mockMyEventsApi({ submissions: [submission('s-talk', todayEv, { status: 'approved', effective_status: 'approved' })] });
      renderPage();
      const card = (await screen.findAllByRole('article'))[0];
      expect(within(card).getByText('Today')).toBeInTheDocument();
      expect(within(card).getByRole('link', { name: /Open QR ticket/ })).toHaveAttribute('href', '/me/events/talk-ev#ticket');
    });

    it('uses the Vietnam calendar day: 23:30 UTC is already the next day in Asia/Ho_Chi_Minh', async () => {
      // 2026-11-26 23:30 UTC = 2026-11-27 06:30 in Vietnam. An event at 09:00 Vietnam on the 27th is today.
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(new Date('2026-11-26T23:30:00Z'));
      const morning = {
        id: 'morning-ev',
        title: 'Event morning-ev',
        status: 'published' as const,
        starts_at: '2026-11-27T02:00:00Z',
        ends_at: '2026-11-27T04:00:00Z',
      };
      mockMyEventsApi({ registrations: [registration('r-m', morning, { status: 'registered', effective_status: 'registered' })] });
      renderPage();
      const card = (await screen.findAllByRole('article'))[0];
      expect(within(card).getByText('Today')).toBeInTheDocument();
    });
  });
});
