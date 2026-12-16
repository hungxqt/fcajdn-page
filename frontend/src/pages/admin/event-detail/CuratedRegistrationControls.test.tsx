import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { clearCsrfToken, setCsrfToken } from '../../../lib/csrf';
import { CuratedRegistrationControls } from './CuratedRegistrationControls';

const response = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

beforeEach(() => setCsrfToken('csrf-admin'));
afterEach(() => {
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('CuratedRegistrationControls', () => {
  it('requires explicit confirmation when a manual add exceeds the advisory target', async () => {
    const bodies: Array<Record<string, unknown>> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.includes('/people-lookup')) {
        return response({ data: [{
          user_id: 'user-1', name: 'Alex Applicant', email: 'alex@example.com',
          event_status: 'none', occupation_status: 'working', school_name: null,
          cloud_experience_band: '1_3', job_title: 'Engineer',
        }] });
      }
      if (url.endsWith('/attendees')) {
        bodies.push(JSON.parse(String(init?.body)) as Record<string, unknown>);
        return bodies.length === 1
          ? response({ error: 'confirmation_required', description: 'Capacity warning.' }, 409)
          : response({ registration_id: 'registration-1' }, 201);
      }
      if (url.endsWith('/registrations')) {
        return response({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 } });
      }
      return response({});
    });

    render(<CuratedRegistrationControls eventId="event-1" eventStatus="published" onUpdated={async () => undefined} />);
    fireEvent.change(screen.getByRole('textbox', { name: 'Find a person to add as an attendee' }), { target: { value: 'Alex' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search people' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Add as attendee' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add attendee' }));
    expect(await screen.findByText(/exceeds the event target or venue limit/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Confirm and add attendee' }));

    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies).toEqual([
      { user_id: 'user-1', confirm_over_limit: false },
      { user_id: 'user-1', confirm_over_limit: true },
    ]);
    expect(await screen.findByText('Alex Applicant was added as an attendee.')).toBeInTheDocument();
  });

  it.each([false, true])('previews decision emails and finalizes once with reject pending %s', async (rejectPending) => {
    const finalized = vi.fn();
    const user = userEvent.setup();
    const calls = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.endsWith('/finalize') && init?.method === 'POST') {
        finalized(JSON.parse(String(init.body)));
        return response({ rejected_count: rejectPending ? 3 : 0, notified_count: rejectPending ? 4 : 1, already_finalized: false });
      }
      if (url.endsWith('/finalize-preview')) {
        return response({ pending_count: 3, unnotified_rejected_count: 1, already_finalized: false });
      }
      return response({});
    });

    render(
      <CuratedRegistrationControls
        eventId="event-1"
        eventStatus="published"
        selectionCounts={{ approved: 8, pending: 3, capacity: rejectPending ? null : 0 }}
        onUpdated={async () => undefined}
      />,
    );
    const section = screen.getByRole('region', { name: 'Finalize attendee selection' });
    expect(within(section).getByText('8')).toBeVisible();
    expect(within(section).getByText('3')).toBeVisible();
    expect(within(section).getByText(rejectPending ? 'Unavailable' : 'Unlimited')).toBeVisible();

    await user.click(within(section).getByRole('button', { name: 'Finalize selection' }));
    const preview = await screen.findByRole('dialog', { name: 'Finalize attendee selection' });
    expect(preview).toHaveTextContent('3 pending attendee applications');
    expect(preview).toHaveTextContent('Decision emails to send: 1');
    await waitFor(() => expect(within(preview).getByRole('button', { name: 'Cancel' })).toHaveFocus());
    await user.keyboard('{Enter}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(calls.mock.calls.every(([, init]) => (init?.method ?? 'GET') === 'GET')).toBe(true);

    await user.click(within(section).getByRole('button', { name: 'Finalize selection' }));
    const confirmation = await screen.findByRole('dialog', { name: 'Finalize attendee selection' });
    const reject = within(confirmation).getByRole('checkbox', { name: /Reject all pending applications now/i });
    expect(reject).not.toBeChecked();
    if (rejectPending) await user.click(reject);
    expect(confirmation).toHaveTextContent('Decision emails to send: ' + (rejectPending ? 4 : 1));
    const confirm = within(confirmation).getByRole('button', { name: 'Finalize event' });
    fireEvent.click(confirm);
    fireEvent.click(confirm);

    expect(finalized).toHaveBeenCalledExactlyOnceWith({ reject_all_pending: rejectPending });
  });
});
