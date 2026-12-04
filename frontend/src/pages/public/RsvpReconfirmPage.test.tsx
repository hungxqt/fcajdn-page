import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { StrictMode } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken } from '../../lib/csrf';
import { RsvpReconfirmPage } from './RsvpReconfirmPage';

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function inspectPayload(overrides: Record<string, unknown> = {}) {
  return {
    event_id: '11111111-1111-4111-8111-111111111111',
    event_title: 'Cloud Architecture Meetup',
    starts_at: '2026-12-20T02:00:00Z',
    ends_at: '2026-12-20T05:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location_type: 'in_person',
    venue_name: 'FCAJ Auditorium',
    reconfirmation_status: 'pending',
    participation_status: 'registered',
    can_confirm: true,
    can_release: true,
    auto_release_enabled: false,
    auto_release_deadline_at: null,
    has_checked_in: false,
    ...overrides,
  };
}

beforeEach(() => {
  clearCsrfToken();
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  window.history.replaceState({}, '', '/');
  vi.restoreAllMocks();
});

describe('RsvpReconfirmPage', () => {
  it('shows a clear message without API calls when token is missing', () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    render(
      <MemoryRouter initialEntries={['/rsvp/reconfirm']}>
        <RsvpReconfirmPage />
      </MemoryRouter>,
    );

    expect(
      screen.getByText(/missing its verification code/i),
    ).toBeInTheDocument();
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('inspects via POST only on mount (scanner-safe even with intent=release) and strips token from address bar', async () => {
    window.history.replaceState({}, '', '/rsvp/reconfirm?token=tok-123&intent=release');
    const calls: Array<{ url: string; method?: string }> = [];
    const replaceStateSpy = vi.spyOn(window.history, 'replaceState');

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      calls.push({ url, method: init?.method });
      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'p.reconfirm-csrf' });
      }
      if (url === '/api/v1/rsvp-reconfirmation/inspect') {
        return jsonResponse(
          inspectPayload({
            auto_release_enabled: true,
            auto_release_deadline_at: '2026-12-19T14:00:00Z',
          }),
        );
      }
      throw new Error(`Unexpected API call on mount: ${url}`);
    });

    render(
      <StrictMode>
        <MemoryRouter initialEntries={['/rsvp/reconfirm?token=tok-123&intent=release']}>
          <RsvpReconfirmPage />
        </MemoryRouter>
      </StrictMode>,
    );

    expect(await screen.findByText('Cloud Architecture Meetup')).toBeInTheDocument();
    expect(screen.getByText(/Unconfirmed spots are automatically released/i)).toBeInTheDocument();
    expect(replaceStateSpy).toHaveBeenCalled();
    expect(calls.some((c) => c.url.includes('/rsvp-reconfirmation/respond'))).toBe(false);
    expect(calls.some((c) => c.url === '/api/v1/rsvp-reconfirmation/inspect')).toBe(true);
  });

  it('confirms attendance explicitly via POST /respond', async () => {
    let statusAfterConfirm = false;
    const calls: Array<{ url: string; body?: string }> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const body = typeof init?.body === 'string' ? init.body : undefined;
      calls.push({ url, body });
      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'p.reconfirm-csrf' });
      }
      if (url === '/api/v1/rsvp-reconfirmation/inspect') {
        return jsonResponse(
          inspectPayload({
            reconfirmation_status: statusAfterConfirm ? 'confirmed' : 'pending',
          }),
        );
      }
      if (url === '/api/v1/rsvp-reconfirmation/respond') {
        statusAfterConfirm = true;
        return jsonResponse({
          reconfirmation_status: 'confirmed',
          participation_status: 'registered',
          ticket_invalidated: false,
          event_id: '11111111-1111-4111-8111-111111111111',
          event_title: 'Cloud Architecture Meetup',
          already_applied: false,
        });
      }
      throw new Error(`Unexpected call: ${url}`);
    });

    render(
      <MemoryRouter initialEntries={['/rsvp/reconfirm?token=tok-confirm&intent=confirm']}>
        <RsvpReconfirmPage />
      </MemoryRouter>,
    );

    const confirmBtn = await screen.findByRole('button', { name: 'Confirm my seat' });
    fireEvent.click(confirmBtn);

    expect(await screen.findByText(/Attendance confirmed/i)).toBeInTheDocument();
    const respondCall = calls.find((c) => c.url === '/api/v1/rsvp-reconfirmation/respond');
    expect(respondCall?.body).toBe(JSON.stringify({ token: 'tok-confirm', action: 'confirm' }));
  });

  it('requires native dialog confirmation before releasing a seat and renders released state', async () => {
    let released = false;
    const calls: Array<{ url: string; body?: string }> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const body = typeof init?.body === 'string' ? init.body : undefined;
      calls.push({ url, body });
      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'p.reconfirm-csrf' });
      }
      if (url === '/api/v1/rsvp-reconfirmation/inspect') {
        return jsonResponse(
          inspectPayload(
            released
              ? {
                  reconfirmation_status: 'released',
                  participation_status: 'cancelled',
                  can_confirm: false,
                  can_release: false,
                }
              : {},
          ),
        );
      }
      if (url === '/api/v1/rsvp-reconfirmation/respond') {
        released = true;
        return jsonResponse({
          reconfirmation_status: 'released',
          participation_status: 'cancelled',
          ticket_invalidated: true,
          event_id: '11111111-1111-4111-8111-111111111111',
          event_title: 'Cloud Architecture Meetup',
          already_applied: false,
        });
      }
      throw new Error(`Unexpected call: ${url}`);
    });

    render(
      <MemoryRouter initialEntries={['/rsvp/reconfirm?token=tok-release']}>
        <RsvpReconfirmPage />
      </MemoryRouter>,
    );

    const openReleaseDialogBtn = await screen.findByRole('button', { name: 'Release my seat' });
    fireEvent.click(openReleaseDialogBtn);

    // Must not call /respond until user confirms inside dialog.
    expect(calls.some((c) => c.url === '/api/v1/rsvp-reconfirmation/respond')).toBe(false);
    expect(await screen.findByText(/Release your RSVP seat\?/i)).toBeInTheDocument();

    const releaseButtons = screen.getAllByRole('button', { name: 'Release my seat' });
    fireEvent.click(releaseButtons[releaseButtons.length - 1]);

    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/v1/rsvp-reconfirmation/respond')).toBe(true);
    });
    expect(await screen.findByText(/ticket invalidated/i)).toBeInTheDocument();
  });

  it('displays checked-in protection state without release button', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'p.reconfirm-csrf' });
      }
      if (url === '/api/v1/rsvp-reconfirmation/inspect') {
        return jsonResponse(
          inspectPayload({
            reconfirmation_status: 'pending',
            can_confirm: true,
            can_release: false,
            has_checked_in: true,
          }),
        );
      }
      throw new Error(`Unexpected call: ${url}`);
    });

    render(
      <MemoryRouter initialEntries={['/rsvp/reconfirm?token=tok-checkedin']}>
        <RsvpReconfirmPage />
      </MemoryRouter>,
    );

    expect(
      await screen.findByText(/already been checked in at the event/i),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Release my seat' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm my seat' })).toBeInTheDocument();
  });
});
