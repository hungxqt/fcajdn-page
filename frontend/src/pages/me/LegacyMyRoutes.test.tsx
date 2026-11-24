import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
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
});
