import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearSession, saveSession } from '../../lib/storage';
import type { RegistrationView, SpeakerSubmissionView } from '../../types/api';
import { MeOverview } from './MeOverview';

const meta = { page: 1, page_size: 100, total_items: 1, total_pages: 1 };

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } }));
}

function submission(status: string, overrides: Partial<SpeakerSubmissionView> = {}): SpeakerSubmissionView {
  return {
    id: `sub-${status}`,
    participation_id: `part-${status}`,
    event: { id: 'ev-spk', title: 'SeaORM Summit', status: 'published', starts_at: '2099-07-01T02:00:00Z', ends_at: '2099-07-01T06:00:00Z' },
    topic_title: 'Tuning PostgreSQL queries',
    status,
    ...overrides,
  } as unknown as SpeakerSubmissionView;
}

function registration(): RegistrationView {
  return {
    id: 'reg-1', status: 'registered', effective_status: 'registered', applied_at: '2026-11-01T09:00:00Z',
    registered_at: '2026-11-02T09:00:00Z', cancelled_at: null, can_cancel_until: null,
    checked_in_at: null, closed_reason: null, application: null,
    event: { id: 'ev-reg', title: 'Tokio Async Day', status: 'published', starts_at: '2099-06-10T02:00:00Z', ends_at: '2099-06-10T05:00:00Z' },
  };
}

function mockApi(regs: RegistrationView[], subs: SpeakerSubmissionView[]) {
  vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
    const url = typeof input === 'string' ? input : input.toString();
    if (url.includes('/api/v1/me/registrations')) return jsonResponse({ data: regs, meta });
    if (url.includes('/api/v1/me/speaker-submissions')) return jsonResponse({ data: subs, meta });
    if (url.includes('/ticket')) return jsonResponse({ error: 'ticket_not_issued' }, 409);
    return jsonResponse({ error: 'not_found' }, 404);
  });
}

function renderOverview() {
  return render(<MemoryRouter><MeOverview /></MemoryRouter>);
}

describe('MeOverview speaker tickets', () => {
  beforeEach(() => saveSession('user-jwt', 3600));
  afterEach(() => { cleanup(); clearSession(); vi.restoreAllMocks(); });

  it('lists an approved proposal as a speaker ticket and hides the empty state', async () => {
    mockApi([], [submission('approved')]);
    renderOverview();
    expect(await screen.findByText('Tuning PostgreSQL queries')).toBeInTheDocument();
    expect(screen.getByText('Speaker')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'View ticket' })).toHaveAttribute('href', '/me/participations/part-approved/ticket');
    expect(screen.queryByText('No upcoming tickets yet.')).toBeNull();
  });

  it('keeps the empty state when the only proposal is pending, revoked or withdrawn', async () => {
    mockApi([], [submission('pending'), submission('revoked'), submission('withdrawn')]);
    renderOverview();
    expect(await screen.findByText('No upcoming tickets yet.')).toBeInTheDocument();
    expect(screen.queryByText('Speaker')).toBeNull();
  });

  it('lists the attendee ticket and the speaker ticket together', async () => {
    mockApi([registration()], [submission('approved', { participation_id: 'part-1', event: { id: 'ev-spk', title: 'SeaORM Summit', status: 'published', starts_at: '2099-07-01T02:00:00Z', ends_at: '2099-07-01T06:00:00Z', timezone: 'Asia/Ho_Chi_Minh' } })]);
    renderOverview();
    expect(await screen.findByText('Tokio Async Day')).toBeInTheDocument();
    expect(screen.getByText('SeaORM Summit')).toBeInTheDocument();
    expect(screen.getByText('Speaker')).toBeInTheDocument();
  });
});
