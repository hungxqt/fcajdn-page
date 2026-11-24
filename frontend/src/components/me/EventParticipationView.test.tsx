import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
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
    expect(within(dialog).getByText(/Are you sure you want to cancel your registration/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel registration' }));
    await waitFor(() => expect(calls).toContainEqual({ method: 'POST', path: '/api/v1/me/registrations/reg1/cancel' }));
    expect(await screen.findByText('Registration canceled.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('img', { name: /Ticket QR code/ })).toBeNull());
    expect(screen.getAllByText('Canceled').length).toBeGreaterThan(0);
  });

  it('withdraws a pending application after confirmation', async () => {
    const user = userEvent.setup();
    const { calls } = mockMyEventsApi({ registrations: [registration('reg1', ev)] });
    renderView();
    await user.click(await screen.findByRole('button', { name: 'Withdraw' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Withdraw' }));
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
});
