import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { BatchReviewModal } from './BatchReviewModal';

beforeEach(() => {
  setCsrfToken('csrf-admin');
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('BatchReviewModal (Wave 3 Finding 20 / API-116)', () => {
  it('renders capacity progress preview, warns when over capacity, and submits batch approve', async () => {
    const onSuccess = vi.fn();
    const onClose = vi.fn();
    let capturedBody: Record<string, unknown> | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/events/evt-1/registrations/batch-review')) {
        capturedBody = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        return new Response(
          JSON.stringify({
            event_id: 'evt-1',
            decision: 'approve',
            processed_count: 3,
            approved_count: 3,
            rejected_count: 0,
            already_target_count: 0,
            waitlist_promoted_count: 0,
            items: [],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { rerender } = render(
      <BatchReviewModal
        open
        decision="approve"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2', 'reg-3']}
        generalSelectedCount={2}
        extraSlotSelectedCount={1}
        capacity={10}
        generalRegisteredCount={9}
        onClose={onClose}
        onSuccess={onSuccess}
      />,
    );

    expect(
      screen.getByRole('progressbar', { name: 'Projected general capacity usage' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Approving 2 applications exceeds the target by 1/i),
    ).toBeInTheDocument();

    rerender(
      <BatchReviewModal
        open
        decision="approve"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2', 'reg-3']}
        generalSelectedCount={2}
        extraSlotSelectedCount={1}
        capacity={10}
        generalRegisteredCount={7}
        onClose={onClose}
        onSuccess={onSuccess}
      />,
    );

    expect(
      screen.queryByText(/exceeds the target by/i),
    ).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Approval note/i), {
      target: { value: 'Welcome to the workshop!' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Confirm approve \(3\)/i }));

    await waitFor(() => {
      expect(onSuccess).toHaveBeenCalledTimes(1);
    });
    expect(capturedBody).toEqual({
      decision: 'approve',
      registration_ids: ['reg-1', 'reg-2', 'reg-3'],
      review_note: 'Welcome to the workshop!',
    });
  });

  it('requires review_note for batch reject and calls onConflictRefresh on 409 conflict', async () => {
    const onSuccess = vi.fn();
    const onConflictRefresh = vi.fn();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          error: 'invalid_state_transition',
          description: 'At least one registration in the batch cannot transition from its current status',
          errors: {
            to: 'rejected',
            conflicting_registrations: [{ registration_id: 'reg-2', status: 'registered' }],
          },
        }),
        { status: 409, headers: { 'Content-Type': 'application/json' } },
      );
    });

    render(
      <BatchReviewModal
        open
        decision="reject"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2']}
        onClose={vi.fn()}
        onSuccess={onSuccess}
        onConflictRefresh={onConflictRefresh}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Confirm reject \(2\)/i }));

    expect(
      await screen.findByText('Enter a rejection reason (1 to 1,000 characters).'),
    ).toBeInTheDocument();
    expect(onSuccess).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText(/Rejection reason/i), {
      target: { value: 'Application does not meet prerequisite experience criteria.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Confirm reject \(2\)/i }));

    await waitFor(() => {
      expect(onConflictRefresh).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText(/1 selected applications are no longer eligible for this batch action/i),
    ).toBeInTheDocument();
  });
});