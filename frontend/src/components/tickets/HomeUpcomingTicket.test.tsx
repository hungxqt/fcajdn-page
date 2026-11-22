import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { HomeUpcomingTicket } from './HomeUpcomingTicket';

const auth = vi.hoisted(() => ({ user: null as null | { id: string } }));
const api = vi.hoisted(() => ({ apiFetch: vi.fn() }));

vi.mock('../../context/AuthContext', () => ({ useAuth: () => auth }));
vi.mock('../../lib/api', () => ({ apiFetch: api.apiFetch }));

function registration(startsInHours: number) {
  const start = new Date(Date.now() + startsInHours * 3600_000);
  const end = new Date(start.getTime() + 2 * 3600_000);
  return {
    id: 'reg-1',
    status: 'registered',
    event: { id: 'event-1', title: 'Cloud Day', starts_at: start.toISOString(), ends_at: end.toISOString() },
  };
}

describe('HomeUpcomingTicket', () => {
  it('renders nothing and calls no API for guests', () => {
    auth.user = null;
    api.apiFetch.mockReset();
    const { container } = render(<MemoryRouter><HomeUpcomingTicket /></MemoryRouter>);
    expect(container).toBeEmptyDOMElement();
    expect(api.apiFetch).not.toHaveBeenCalled();
  });

  it('shows the banner for a member with an approved ticket starting within 72 hours', async () => {
    auth.user = { id: 'user-1' };
    api.apiFetch.mockReset().mockResolvedValue({ data: [registration(24)], meta: {} });
    render(<MemoryRouter><HomeUpcomingTicket /></MemoryRouter>);
    expect(await screen.findByRole('link', { name: /View QR ticket/ })).toHaveAttribute(
      'href',
      '/me/participations/reg-1/ticket',
    );
    expect(api.apiFetch).toHaveBeenCalledWith('/api/v1/me/registrations', expect.objectContaining({
      query: { sort: 'event_starts_at', page: 1, page_size: 100 },
    }));
  });

  it('renders nothing when the next ticket is more than 72 hours away', async () => {
    auth.user = { id: 'user-1' };
    api.apiFetch.mockReset().mockResolvedValue({ data: [registration(80)], meta: {} });
    const { container } = render(<MemoryRouter><HomeUpcomingTicket /></MemoryRouter>);
    await vi.waitFor(() => expect(api.apiFetch).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });
});
