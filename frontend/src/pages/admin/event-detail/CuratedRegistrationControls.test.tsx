import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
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

  it('shows the pending count and explicitly confirms rejection before finalizing', async () => {
    let finalizeBody: Record<string, unknown> | null = null;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'POST') {
        finalizeBody = JSON.parse(String(init.body)) as Record<string, unknown>;
        return response({ rejected_count: 3, notified_count: 3, already_finalized: false });
      }
      return response({ pending_count: 3, unnotified_rejected_count: 1, already_finalized: false });
    });

    render(<CuratedRegistrationControls eventId="event-1" eventStatus="published" onUpdated={async () => undefined} />);
    fireEvent.click(screen.getByRole('button', { name: 'Finalize selection' }));
    expect(await screen.findByText((_content, element) =>
      element?.tagName === 'P' && element.textContent?.includes('3 pending attendee applications') === true,
    )).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText(/Reject all pending applications now/i));
    fireEvent.click(screen.getByRole('button', { name: 'Finalize event' }));

    await waitFor(() => expect(finalizeBody).toEqual({ reject_all_pending: true }));
    expect(await screen.findByText(/pending applications were rejected and notified/i)).toBeInTheDocument();
  });
});
