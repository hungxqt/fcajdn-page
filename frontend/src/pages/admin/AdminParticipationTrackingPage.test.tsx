import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { AdminParticipationTrackingPage } from './AdminParticipationTrackingPage';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('AdminParticipationTrackingPage', () => {
  it('renders repeated rows for the same event and participation type without duplicate React keys', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const event = { event_id: 'ev-1', title: 'Cloud day', status: 'published', participation_type: 'attendee', participation_status: 'registered', starts_at: '2027-01-01T00:00:00Z', outcome: 'participated' };
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => new Response(JSON.stringify({
      data: [{ id: 'u1', name: 'Tran Minh', email: 'minh@example.test', cancelled_after_approval: 0, admin_revoked: 1, no_shows: 0, last_events: [event, { ...event, participation_status: 'rejected' }] }],
    }), { status: 200, headers: { 'Content-Type': 'application/json' } }));
    render(<AdminParticipationTrackingPage />);
    expect(await screen.findAllByText('Cloud day')).toHaveLength(2);
    expect(consoleError.mock.calls.some((call) => String(call[0]).includes('same key'))).toBe(false);
  });
});
