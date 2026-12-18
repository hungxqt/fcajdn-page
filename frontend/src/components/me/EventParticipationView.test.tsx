import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Link, MemoryRouter, Route, Routes } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { eventWindow, mockMyEventsApi, registration, submission, ticketFor } from '../../test/myEventsFixtures';
import { EventParticipationView } from './EventParticipationView';

beforeEach(() => {
  setCsrfToken('csrf-member');
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  clearCsrfToken();
  vi.restoreAllMocks();
});

const ev = eventWindow('ev1', 48);

const registeredRow = () =>
  registration('reg1', ev, { status: 'registered', effective_status: 'registered', registered_at: '2026-11-03T00:00:00Z' });

function renderView(entries: string[] = ['/me/events/ev1'], index?: number) {
  return render(
    <MemoryRouter initialEntries={entries} initialIndex={index}>
      <Routes>
        <Route path="/me" element={<div>My events list</div>} />
        <Route path="/me/events/:eventId" element={<EventParticipationView />} />
        <Route path="/somewhere" element={<Link to="/me/events/ev1">open event</Link>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('EventParticipationView', () => {
  it('shows the QR, the ticket code, download and the check-in state for a registered attendee', async () => {
    const { calls } = mockMyEventsApi({
      registrations: [registeredRow()],
      tickets: { reg1: ticketFor('reg1', ev) },
    });
    renderView();
    expect(await screen.findByRole('heading', { level: 1, name: 'Event ev1' })).toBeInTheDocument();
    expect(await screen.findByRole('img', { name: 'Ticket QR code ABCD1234EF5678900123' })).toBeInTheDocument();
    expect(screen.getByLabelText('Ticket code ABCD 1234 EF56 7890 0123')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /Download ticket/ }).length).toBeGreaterThan(0);
    expect(screen.getByText(/^Opens /)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Your ticket' })).toBeInTheDocument();
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/reg1/ticket')).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
    expect(await screen.findByText('Hall A — Da Nang')).toBeInTheDocument();
  });

  it('shows no QR and fetches no ticket for a pending application, with Withdraw and the reason', async () => {
    const { calls } = mockMyEventsApi({ registrations: [registration('reg1', ev)] });
    renderView();
    expect(await screen.findByRole('heading', { level: 1, name: 'Event ev1' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Withdraw' })).toBeInTheDocument();
    expect(screen.getByText('I want to learn.')).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /Ticket QR code/ })).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Your ticket' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    expect(calls.some((call) => call.path.endsWith('/ticket'))).toBe(false);
  });

  it.each(['timer', 'return to tab'])('expires an open pending application at event start (%s)', async (update) => {
    vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
    const startingSoon = eventWindow('ev1', 1 / 60);
    const { calls } = mockMyEventsApi({ registrations: [registration('reg-clock', startingSoon)] });
    await act(async () => { renderView(); });

    const section = within(screen.getByRole('region', { name: 'Registration' }));
    expect(section.getByText('Pending review')).toBeInTheDocument();
    expect(section.getByRole('button', { name: 'Withdraw' })).toBeInTheDocument();
    const requestCount = calls.length;

    if (update === 'timer') {
      await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    } else {
      vi.setSystemTime(Date.parse(startingSoon.starts_at));
      fireEvent(document, new Event('visibilitychange'));
    }

    expect(section.getByText('Application expired')).toBeInTheDocument();
    expect(section.queryByText('Pending review')).not.toBeInTheDocument();
    expect(section.getByText('The event started before your application was reviewed.')).toBeInTheDocument();
    expect(section.queryByRole('button', { name: 'Withdraw' })).not.toBeInTheDocument();
    expect(calls).toHaveLength(requestCount);
  });

  it.each(['application_expired', 'event_completed'])('shows expired applications without ticket or withdrawal (%s)', async (effectiveStatus) => {
    const expiredEvent = effectiveStatus === 'event_completed'
      ? { ...eventWindow('ev1', -48), status: 'completed' as const }
      : eventWindow('ev1', -1);
    const { calls } = mockMyEventsApi({
      registrations: [registration('reg1', ev, { event: expiredEvent, effective_status: effectiveStatus })],
    });
    renderView();
    const registrationSection = within(await screen.findByRole('region', { name: 'Registration' }));
    expect(registrationSection.getByText('Application expired')).toBeInTheDocument();
    expect(registrationSection.getByText('The event started before your application was reviewed.')).toBeInTheDocument();
    expect(registrationSection.queryByRole('button', { name: /withdraw|cancel registration/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Your ticket' })).not.toBeInTheDocument();
    expect(calls.some((call) => call.path.endsWith('/ticket'))).toBe(false);
  });

  it('shows Not selected with Apply again link for rejected rows (without review note) and blocks re-apply when revoked', async () => {
    mockMyEventsApi({
      registrations: [registration('reg1', ev, { status: 'rejected', effective_status: 'rejected', closed_reason: 'rejected_by_admin' })],
    });
    renderView();
    expect((await screen.findAllByText('Not selected')).length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: 'Apply again' })).toHaveAttribute('href', '/events/ev1');
    expect(document.body).not.toHaveTextContent(/review note/i);

    cleanup();
    mockMyEventsApi({
      registrations: [registration('reg2', ev, { status: 'revoked', effective_status: 'revoked', closed_reason: 'revoked_by_admin' })],
    });
    renderView();
    expect((await screen.findAllByText('Revoked')).length).toBeGreaterThan(0);
    expect(screen.getByText(/revoked by an organizer/i)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Apply again' })).toBeNull();
  });

  it('hides Cancel registration once the ticket reports a check-in and shows when it happened', async () => {
    mockMyEventsApi({
      registrations: [registeredRow()],
      tickets: { reg1: ticketFor('reg1', ev, { checked_in_at: new Date().toISOString() }) },
    });
    renderView();
    expect(await screen.findByText(/^Checked in at /)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
  });

  it('does not offer Cancel registration before the ticket state is known', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const api = mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
    const base = api.spy.getMockImplementation();
    api.spy.mockImplementation(async (input, init) => {
      if (String(input).includes('/ticket')) await gate;
      return base ? base(input, init) : new Response('{}');
    });
    renderView();
    await screen.findByRole('heading', { level: 2, name: 'Registration' });
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    release();
    expect(await screen.findByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
  });

  it('cancels a registration after confirmation and drops the ticket', async () => {
    const user = userEvent.setup();
    const { calls } = mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
    renderView();
    await user.click(await screen.findByRole('button', { name: 'Cancel registration' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('Your ticket will be void.');
    expect(dialog).toHaveTextContent('Organizers may review pending applications when seats free up.');
    expect(dialog).toHaveTextContent('You can apply again while registration is open if you have attempts left.');
    await user.click(within(dialog).getByRole('button', { name: 'Cancel registration' }));
    await waitFor(() => expect(calls).toContainEqual({ method: 'POST', path: '/api/v1/me/registrations/reg1/cancel' }));
    expect(await screen.findByText('Registration canceled.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('img', { name: /Ticket QR code/ })).toBeNull());
    expect(screen.getAllByText('Canceled').length).toBeGreaterThan(0);
  });

  it('withdraws a pending application after confirmation', async () => {
    const user = userEvent.setup();
    const { calls } = mockMyEventsApi({
      registrations: [registration('reg1', ev)],
      events: { ev1: { registration_window: { opens_at: null, closes_at: null, is_open: false } } },
    });
    renderView();
    await user.click(await screen.findByRole('button', { name: 'Withdraw' }));
    const dialog = await screen.findByRole('dialog', { name: 'Withdraw application' });
    expect(dialog).toHaveTextContent('Withdrawing stops review of your application.');
    expect(dialog).toHaveTextContent('The application window is closed.');
    await user.click(within(dialog).getByRole('button', { name: 'Withdraw application' }));
    await waitFor(() => expect(calls).toContainEqual({ method: 'POST', path: '/api/v1/me/registrations/reg1/cancel' }));
    expect(await screen.findByText('Registration application withdrawn.')).toBeInTheDocument();
  });

  it('shows the speaker chip and the manage link, and only a line for a converted attendee row', async () => {
    mockMyEventsApi({
      registrations: [
        registration('reg1', ev, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'converted_to_speaker' }),
      ],
      submissions: [submission('sub1', ev, { status: 'approved', effective_status: 'approved' })],
    });
    renderView();
    expect(await screen.findByText('You are speaking at this event.')).toBeInTheDocument();
    expect(screen.getAllByText('Speaker: Approved - replaces attendee registration').length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: 'Manage proposal and slides' })).toHaveAttribute('href', '/me/submissions/sub1');
    expect(screen.queryByText('Canceled')).toBeNull();
    expect(screen.queryByRole('img', { name: /Ticket QR code/ })).toBeNull();
  });

  it('offers the calendar download for a registered attendee of an upcoming event only', async () => {
    mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
    renderView();
    expect(await screen.findByRole('button', { name: /Add to calendar/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Rate event/ })).toBeNull();
  });

  it('offers Rate event only for a registered attendee after the event ended', async () => {
    const ended = eventWindow('ev1', -30);
    mockMyEventsApi({
      registrations: [registration('reg1', ended, { status: 'registered', effective_status: 'registered' })],
      tickets: { reg1: ticketFor('reg1', ended) },
    });
    renderView();
    expect(await screen.findByRole('link', { name: /Rate event/ })).toHaveAttribute('href', '/events/ev1?tab=feedback');
    expect(screen.queryByRole('button', { name: /Add to calendar/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
  });

  it('says so when the member has no participation in the event', async () => {
    mockMyEventsApi({});
    renderView();
    expect(await screen.findByText('You have no participation in this event')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'View event page' })).toHaveAttribute('href', '/events/ev1');
  });

  it('Back uses history when there is a previous page', async () => {
    const user = userEvent.setup();
    mockMyEventsApi({ registrations: [registration('reg1', ev)] });
    renderView(['/somewhere', '/me/events/ev1'], 1);
    await user.click(await screen.findByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('link', { name: 'open event' })).toBeInTheDocument();
    expect(screen.queryByText('My events list')).toBeNull();
  });

  it('Back falls back to My events when the page was opened directly', async () => {
    const user = userEvent.setup();
    mockMyEventsApi({ registrations: [registration('reg1', ev)] });
    renderView(['/me/events/ev1']);
    await user.click(await screen.findByRole('button', { name: 'Back' }));
    expect(await screen.findByText('My events list')).toBeInTheDocument();
  });

  it('shows date, time and venue on separate lines without a sidebar', async () => {
    mockMyEventsApi({ registrations: [registration('reg1', ev)] });
    renderView();
    await screen.findByRole('heading', { level: 1, name: 'Event ev1' });
    const header = document.querySelector('[data-slot="event-view-header"]') as HTMLElement;
    const date = header.querySelector('[data-slot="event-date"]') as HTMLElement;
    const time = header.querySelector('[data-slot="event-time"]') as HTMLElement;
    expect(date.textContent).toMatch(/\d{4}$/);
    expect(time.textContent).toMatch(/GMT\+7$/);
    expect(date.contains(time)).toBe(false);
    expect(await screen.findByText('Hall A — Da Nang')).not.toBe(time);
    expect(screen.queryByRole('navigation', { name: 'Account' })).toBeNull();
  });

  it('UX-02: shows the QR ticket of an approved speaker directly on the event view', async () => {
    const { calls } = mockMyEventsApi({
      submissions: [submission('sub1', ev, { status: 'approved', effective_status: 'approved' })],
      tickets: { 'part-sub1': ticketFor('part-sub1', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
    });
    renderView();
    expect(await screen.findByRole('img', { name: 'Ticket QR code ABCD1234EF5678900123' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Your ticket' })).toBeInTheDocument();
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/part-sub1/ticket')).toHaveLength(1);
  });

  it('UX-02: a speaker whose proposal is not approved gets no ticket and no ticket request', async () => {
    const { calls } = mockMyEventsApi({ submissions: [submission('sub1', ev)] });
    renderView();
    expect(await screen.findByRole('heading', { level: 2, name: 'Speaker' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Your ticket' })).toBeNull();
    expect(calls.some((call) => call.path.endsWith('/ticket'))).toBe(false);
  });

  it('3.1·1: keeps the loaded QR and says it is offline when a background refresh fails', async () => {
    const api = mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
    const base = api.spy.getMockImplementation();
    let offline = false;
    api.spy.mockImplementation(async (input, init) => {
      if (offline && String(input).includes('/ticket')) throw new TypeError('Failed to fetch');
      return base ? base(input, init) : new Response('{}');
    });
    const user = userEvent.setup();
    renderView();
    expect(await screen.findByRole('img', { name: /Ticket QR code/ })).toBeInTheDocument();
    offline = true;
    await user.click(screen.getByRole('button', { name: /Refresh status/ }));
    expect(await screen.findByText(/You appear to be offline/, {}, { timeout: 5000 })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Ticket QR code/ })).toBeInTheDocument();
    expect(screen.queryByText(/Could not load your ticket/)).toBeNull();
  }, 10000);

  it('refreshes the ticket once when focus and visibilitychange arrive together', async () => {
    const { calls } = mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
    renderView();
    await screen.findByRole('img', { name: /Ticket QR code/ });
    const ticketCalls = () => calls.filter((call) => call.path === '/api/v1/me/participations/reg1/ticket').length;
    expect(ticketCalls()).toBe(1);
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(ticketCalls()).toBe(2));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(ticketCalls()).toBe(2);
  });

  it('3.1·4: during check-in puts the ticket first, keeps the screen on and offers a full-screen QR', async () => {
    const live = eventWindow('ev1', 1);
    const release = vi.fn(async () => undefined);
    const request = vi.fn(async () => ({ released: false, release }));
    Object.defineProperty(navigator, 'wakeLock', { configurable: true, value: { request } });
    try {
      mockMyEventsApi({
        registrations: [registration('reg1', live, { status: 'registered', effective_status: 'registered' })],
        tickets: { reg1: ticketFor('reg1', live) },
      });
      const user = userEvent.setup();
      const view = renderView();
      await screen.findByRole('img', { name: /Ticket QR code/ });
      const section = document.querySelector('[data-slot="ticket-section"]') as HTMLElement;
      const header = document.querySelector('[data-slot="event-view-header"]') as HTMLElement;
      expect(section).toHaveAttribute('data-gate', 'true');
      expect(section.compareDocumentPosition(header) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      await waitFor(() => expect(request).toHaveBeenCalledWith('screen'));

      await user.click(screen.getByRole('button', { name: /Enlarge QR code/ }));
      const dialog = await screen.findByRole('dialog');
      expect(within(dialog).getByRole('img', { name: 'Enlarged ticket QR code ABCD1234EF5678900123' })).toBeInTheDocument();
      // Paper scope: white in every theme (Light tokens pinned by .theme-paper).
      expect(dialog).toHaveClass('theme-paper', 'bg-surface-base');

      view.unmount();
      expect(release).toHaveBeenCalled();
    } finally {
      Reflect.deleteProperty(navigator, 'wakeLock');
    }
  });

  it('3.1·4: before the check-in window the page keeps its usual order and asks for no wake lock', async () => {
    const request = vi.fn();
    Object.defineProperty(navigator, 'wakeLock', { configurable: true, value: { request } });
    try {
      mockMyEventsApi({ registrations: [registeredRow()], tickets: { reg1: ticketFor('reg1', ev) } });
      renderView();
      await screen.findByRole('img', { name: /Ticket QR code/ });
      const section = document.querySelector('[data-slot="ticket-section"]') as HTMLElement;
      const header = document.querySelector('[data-slot="event-view-header"]') as HTMLElement;
      expect(section).not.toHaveAttribute('data-gate');
      expect(header.compareDocumentPosition(section) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(request).not.toHaveBeenCalled();
    } finally {
      Reflect.deleteProperty(navigator, 'wakeLock');
    }
  });

  it('3.1·4: the page works when the browser has no wake lock', async () => {
    const live = eventWindow('ev1', 1);
    expect('wakeLock' in navigator).toBe(false);
    mockMyEventsApi({
      registrations: [registration('reg1', live, { status: 'registered', effective_status: 'registered' })],
      tickets: { reg1: ticketFor('reg1', live) },
    });
    renderView();
    expect(await screen.findByRole('img', { name: /Ticket QR code/ })).toBeInTheDocument();
    expect(document.querySelector('[data-slot="ticket-section"]')).toHaveAttribute('data-gate', 'true');
  });

  it('3.1·4: once checked in the ticket goes back below the event header', async () => {
    const live = eventWindow('ev1', 1);
    mockMyEventsApi({
      registrations: [registration('reg1', live, { status: 'registered', effective_status: 'registered' })],
      tickets: { reg1: ticketFor('reg1', live, { checked_in_at: new Date().toISOString() }) },
    });
    renderView();
    await screen.findByText(/^Checked in at /);
    expect(document.querySelector('[data-slot="ticket-section"]')).not.toHaveAttribute('data-gate');
  });

  it('3.1·5: shows the venue on the ticket with a map link and a copy button', async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    mockMyEventsApi({
      registrations: [registeredRow()],
      tickets: { reg1: ticketFor('reg1', ev) },
      events: { ev1: { location: { type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null } } },
    });
    renderView();
    const ticketCard = await screen.findByLabelText('Event ticket');
    const venue = await waitFor(() => {
      const node = ticketCard.querySelector('[data-slot="ticket-venue"]') as HTMLElement | null;
      expect(node).not.toBeNull();
      return node as HTMLElement;
    });
    expect(within(venue).getByText('Hall A')).toBeInTheDocument();
    expect(within(venue).getByText('1 Bach Dang, Da Nang')).toBeInTheDocument();
    const map = within(venue).getByRole('link', { name: /Open in Maps/ });
    expect(map).toHaveAttribute('href', 'https://www.google.com/maps/search/?api=1&query=Hall%20A%2C%201%20Bach%20Dang%2C%20Da%20Nang');
    expect(map).toHaveAttribute('target', '_blank');
    expect(map).toHaveAttribute('rel', 'noopener noreferrer');
    fireEvent.click(within(venue).getByRole('button', { name: /Copy address/ }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('Hall A, 1 Bach Dang, Da Nang'));
    expect(await within(venue).findByText('Address copied.')).toBeInTheDocument();
  });

  it.each(['Da Nang', null])('shows an unavailable address for an in-person ticket (%j)', async (name) => {
    mockMyEventsApi({
      registrations: [registeredRow()],
      tickets: { reg1: ticketFor('reg1', ev) },
      events: { ev1: { location: { type: 'in_person', venue_name: name, venue_address: null, online_url: null } } },
    });
    renderView();
    const ticketCard = within(await screen.findByLabelText('Event ticket'));
    expect(await ticketCard.findByText('Address unavailable.')).toBeInTheDocument();
    if (name) expect(ticketCard.getByText(name)).toBeInTheDocument();
    expect(ticketCard.queryByRole('link', { name: 'Open in Maps' })).not.toBeInTheDocument();
    expect(ticketCard.queryByRole('button', { name: 'Copy address' })).not.toBeInTheDocument();
  });

  it('3.1·5: an online event shows no venue on the ticket', async () => {
    mockMyEventsApi({
      registrations: [registeredRow()],
      tickets: { reg1: ticketFor('reg1', ev) },
      events: { ev1: { location: { type: 'online', venue_name: null, venue_address: null, online_url: 'https://meet.example.test' } } },
    });
    renderView();
    const ticketCard = await screen.findByLabelText('Event ticket');
    await screen.findByText('Online');
    expect(ticketCard.querySelector('[data-slot="ticket-venue"]')).toBeNull();
    expect(within(ticketCard).queryByRole('link', { name: /Open in Maps/ })).toBeNull();
  });
});
