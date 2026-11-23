import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { RegistrationView } from '../../types/api';
import { findUpcomingTicketRegistration, UpcomingTicketBanner } from './UpcomingTicketBanner';

function registration(startsAt: string, endsAt: string, status: RegistrationView['status'] = 'registered', id = 'registration-1'): RegistrationView {
  return {
    id,
    status,
    effective_status: status,
    applied_at: startsAt,
    registered_at: status === 'registered' ? '2026-11-01T00:00:00Z' : null,
    cancelled_at: null,
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: null,
    application: null,
    event: {
      id: 'event-1',
      title: 'FCAJ Đà Nẵng',
      status: 'published',
      starts_at: startsAt,
      ends_at: endsAt,
    },
  };
}

describe('UpcomingTicketBanner', () => {
  const now = new Date('2026-11-20T00:00:00Z');

  it('selects an approved ticket from 72 hours before start until event end', () => {
    const outside = registration('2026-11-23T00:00:01Z', '2026-11-23T04:00:00Z', 'registered', 'outside');
    const inside = registration('2026-11-23T00:00:00Z', '2026-11-23T04:00:00Z', 'registered', 'inside');
    const ongoing = registration('2026-11-19T23:00:00Z', '2026-11-20T01:00:00Z', 'registered', 'ongoing');
    const pending = registration('2026-11-21T00:00:00Z', '2026-11-21T04:00:00Z', 'pending');

    expect(findUpcomingTicketRegistration([outside, pending], now)).toBeNull();
    expect(findUpcomingTicketRegistration([outside, inside], now)?.id).toBe(inside.id);
    expect(findUpcomingTicketRegistration([ongoing], now)?.id).toBe(ongoing.id);
  });

  it('floors relative days and keeps sub-48-hour values in hours', () => {
    const cases = [
      ['2026-11-21T01:00:00Z', 'Event starts in 25 hr'],
      ['2026-11-21T23:00:00Z', 'Event starts in 47 hr'],
      ['2026-11-22T00:00:00Z', 'Event starts in 2 days'],
      ['2026-11-22T23:00:00Z', 'Event starts in 2 days'],
    ] as const;

    for (const [startsAt, label] of cases) {
      const view = render(
        <MemoryRouter>
          <UpcomingTicketBanner
            registration={registration(startsAt, '2026-11-24T00:00:00Z')}
            now={now}
          />
        </MemoryRouter>,
      );
      expect(screen.getByText(label)).toBeInTheDocument();
      view.unmount();
    }
  });

  it('links to the existing ticket route and explains offline use', () => {
    const item = registration('2026-11-21T00:00:00Z', '2026-11-21T04:00:00Z');
    render(<MemoryRouter><UpcomingTicketBanner registration={item} now={now} /></MemoryRouter>);
    expect(screen.getByText('Event starts in 24 hr')).toBeInTheDocument();
    expect(screen.getByText('Save your ticket for offline use.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /View QR ticket/i })).toHaveAttribute('href', '/me/participations/registration-1/ticket');
  });
});
