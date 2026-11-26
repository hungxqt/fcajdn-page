import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Link, MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { eventWindow, mockMyEventsApi, registration, ticketFor } from '../../test/myEventsFixtures';
import { LegacyParticipationsRedirect, LegacyTicketRedirect } from './LegacyMyRoutes';

vi.mock('../../context/AuthContext', () => ({ useAuth: () => ({ user: { id: 'u1', role: 'user' } }) }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function Where() {
  const location = useLocation();
  return <div data-testid="where">{`${location.pathname}${location.search}${location.hash}`}</div>;
}

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/me/participations" element={<LegacyParticipationsRedirect />} />
        <Route path="/me/registrations" element={<LegacyParticipationsRedirect />} />
        <Route path="/me/participations/:participationId/ticket" element={<LegacyTicketRedirect />} />
        <Route path="*" element={<Where />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('legacy list redirects', () => {
  it.each([
    ['/me/participations', '/me'],
    ['/me/participations?tab=registrations', '/me'],
    ['/me/participations?tab=submissions', '/me'],
    ['/me/participations?tab=history', '/me?tab=past'],
    ['/me/registrations', '/me'],
    ['/me/participations?tab=submissions&event_id=ev9', '/me/events/ev9'],
  ])('%s goes to %s', async (from, to) => {
    renderAt(from);
    expect(await screen.findByTestId('where')).toHaveTextContent(to);
    expect(screen.getByTestId('where').textContent).toBe(to);
  });
});

describe('legacy ticket redirect', () => {
  it('sends an attendee ticket link to the event view, looked up from the ticket', async () => {
    const ev = eventWindow('ev7', 24);
    mockMyEventsApi({
      registrations: [registration('reg7', ev, { status: 'registered', effective_status: 'registered' })],
      tickets: { reg7: ticketFor('reg7', ev) },
    });
    renderAt('/me/participations/reg7/ticket');
    expect(await screen.findByTestId('where')).toHaveTextContent('/me/events/ev7#ticket');
  });

  it('keeps the standalone ticket page for a speaker ticket', async () => {
    const ev = eventWindow('ev8', 24);
    mockMyEventsApi({
      tickets: { 'part-s8': ticketFor('part-s8', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
    });
    renderAt('/me/participations/part-s8/ticket');
    expect(await screen.findByLabelText('Event ticket')).toBeInTheDocument();
    expect(screen.queryByTestId('where')).toBeNull();
    expect(await screen.findByRole('link', { name: /Back to My events/ })).toHaveAttribute('href', '/me');
  });

  it('PERF-07: reads a speaker ticket once and reuses it for the standalone page', async () => {
    const ev = eventWindow('ev8', 24);
    const { calls } = mockMyEventsApi({
      tickets: { 'part-s8': ticketFor('part-s8', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
    });
    renderAt('/me/participations/part-s8/ticket');
    expect(await screen.findByRole('img', { name: /Ticket QR code/ })).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/part-s8/ticket')).toHaveLength(1);
  });

  it('PERF-07: a failed lookup is shown by the standalone page without a second request', async () => {
    const { calls } = mockMyEventsApi({});
    renderAt('/me/participations/missing/ticket');
    expect(await screen.findByText(/could not be found, or you do not have permission/)).toBeInTheDocument();
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/missing/ticket')).toHaveLength(1);
  });

  it('PERF-04: focus and visibilitychange together refresh the speaker ticket once', async () => {
    const ev = eventWindow('ev8', 24);
    const { calls } = mockMyEventsApi({
      tickets: { 'part-s8': ticketFor('part-s8', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
    });
    renderAt('/me/participations/part-s8/ticket');
    await screen.findByRole('img', { name: /Ticket QR code/ });
    const ticketCalls = () => calls.filter((call) => call.path === '/api/v1/me/participations/part-s8/ticket').length;
    expect(ticketCalls()).toBe(1);
    act(() => {
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(ticketCalls()).toBe(2));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(ticketCalls()).toBe(2);
    // Another focus without leaving the page first is a duplicate.
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(ticketCalls()).toBe(2);
    // Leaving the window and coming back refreshes again, once.
    act(() => {
      window.dispatchEvent(new Event('blur'));
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(ticketCalls()).toBe(3));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(ticketCalls()).toBe(3);
  });

  it('3.1·1: keeps the speaker QR on screen with an offline notice when a refresh fails', async () => {
    const ev = eventWindow('ev8', 24);
    const api = mockMyEventsApi({
      tickets: { 'part-s8': ticketFor('part-s8', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
    });
    const base = api.spy.getMockImplementation();
    let offline = false;
    api.spy.mockImplementation(async (input, init) => {
      if (offline && String(input).includes('/ticket')) {
        return new Response(JSON.stringify({ error: 'internal_error', description: 'Down' }), { status: 503 });
      }
      return base ? base(input, init) : new Response('{}');
    });
    const user = userEvent.setup();
    renderAt('/me/participations/part-s8/ticket');
    await screen.findByRole('img', { name: /Ticket QR code/ });
    offline = true;
    await user.click(screen.getByRole('button', { name: /Refresh status/ }));
    expect(await screen.findByText(/You appear to be offline/, {}, { timeout: 8000 })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Ticket QR code/ })).toBeInTheDocument();
    expect(screen.queryByText('Could not open ticket')).toBeNull();
  }, 15000);

  it('Vòng 2 #1: moving from speaker ticket A to B on the same router reads B exactly once', async () => {
    const evA = eventWindow('evA', 24);
    const evB = eventWindow('evB', 48);
    const { calls } = mockMyEventsApi({
      tickets: {
        'part-a': ticketFor('part-a', evA, { participant: { name: 'Speaker One', type: 'speaker' } }),
        'part-b': ticketFor('part-b', evB, {
          ticket_id: 'BBBB1234EF5678900123',
          qr_payload: 'EH1:BBBB1234EF5678900123',
          participant: { name: 'Speaker One', type: 'speaker' },
        }),
      },
    });
    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/me/participations/part-a/ticket']}>
        <Link to="/me/participations/part-b/ticket">to ticket B</Link>
        <Routes>
          <Route path="/me/participations/:participationId/ticket" element={<LegacyTicketRedirect />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('img', { name: 'Ticket QR code ABCD1234EF5678900123' })).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'to ticket B' }));
    expect(await screen.findByRole('img', { name: 'Ticket QR code BBBB1234EF5678900123' })).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/part-a/ticket')).toHaveLength(1);
    expect(calls.filter((call) => call.path === '/api/v1/me/participations/part-b/ticket')).toHaveLength(1);
    // Ticket A is never shown under the URL of B.
    expect(screen.queryByRole('img', { name: 'Ticket QR code ABCD1234EF5678900123' })).toBeNull();
  });

  it('Vòng 2 #2: the standalone speaker ticket shows the venue with Maps and Copy, from the event detail', async () => {
    const ev = eventWindow('ev8', 24);
    const { calls } = mockMyEventsApi({
      tickets: { 'part-s8': ticketFor('part-s8', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
      events: { ev8: { location: { type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null } } },
    });
    renderAt('/me/participations/part-s8/ticket');
    const map = await screen.findByRole('link', { name: /Open in Maps/ });
    expect(map).toHaveAttribute('href', 'https://www.google.com/maps/search/?api=1&query=Hall%20A%2C%201%20Bach%20Dang%2C%20Da%20Nang');
    expect(screen.getByRole('button', { name: /Copy address/ })).toBeInTheDocument();
    expect(calls.filter((call) => call.path === '/api/v1/events/ev8')).toHaveLength(1);
  });

  it('Vòng 2 #2: the standalone ticket of an online event shows no venue actions', async () => {
    const ev = eventWindow('ev9', 24);
    mockMyEventsApi({
      tickets: { 'part-s9': ticketFor('part-s9', ev, { participant: { name: 'Speaker One', type: 'speaker' } }) },
      events: { ev9: { location: { type: 'online', venue_name: null, venue_address: null, online_url: 'https://meet.example.test' } } },
    });
    renderAt('/me/participations/part-s9/ticket');
    await screen.findByRole('img', { name: /Ticket QR code/ });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByRole('link', { name: /Open in Maps/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Copy address/ })).toBeNull();
  });
});
