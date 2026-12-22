import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import { EntryDialog } from './EntryDialogs';

const stepUp = vi.hoisted(() => ({ props: null as null | { googleRedirectAfter?: string } }));
vi.mock('../../account/StepUpModal', () => ({
  StepUpModal: (props: { googleRedirectAfter?: string; onVerified: () => void }) => {
    stepUp.props = props;
    return (
      <div role="dialog" aria-label="Verify your identity">
        <button type="button" onClick={() => void props.onVerified()}>
          Verify
        </button>
      </div>
    );
  },
}));

const RESULT = {
  operation_id: 'op-1',
  operation_type: 'adjustment',
  member_id: 'member-1',
  entries: [],
  tier_changes: [],
  total_after: 42,
  rule_id: null,
  evidence_count: 0,
};

describe('EntryDialog write flow (design 4.13 Admin page)', () => {
  beforeEach(() => {
    setCsrfToken('test-csrf');
    stepUp.props = null;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('keeps its idempotency key across a step-up retry and returns to the same admin URL', async () => {
    const bodies: Record<string, unknown>[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      bodies.push(JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>);
      if (bodies.length === 1) {
        return Response.json(
          {
            error: 'step_up_required',
            description: 'Verify your identity.',
            errors: { action: 'admin_security_action', allowed_methods: ['password', 'google_oauth'] },
          },
          { status: 403 },
        );
      }
      return Response.json(RESULT);
    });
    const onDone = vi.fn();
    render(
      <MemoryRouter initialEntries={['/admin/contributions?member=member-1']}>
        <EntryDialog memberId="member-1" memberName="Minh" onClose={() => {}} onDone={onDone} />
      </MemoryRouter>,
    );

    fireEvent.change(screen.getByLabelText(/Entry type/), { target: { value: 'adjustment' } });
    fireEvent.change(screen.getByLabelText(/^Points/), { target: { value: '-5' } });
    fireEvent.change(screen.getByLabelText(/Public description/), { target: { value: 'Correction' } });
    fireEvent.change(screen.getByLabelText(/Internal reason/), { target: { value: 'Duplicate award removed' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save entry' }));

    const verify = await screen.findByRole('button', { name: 'Verify' });
    expect(stepUp.props?.googleRedirectAfter).toBe('/admin/contributions?member=member-1');
    fireEvent.click(verify);

    await waitFor(() => expect(onDone).toHaveBeenCalledWith(RESULT));
    expect(bodies).toHaveLength(2);
    expect(bodies[0].idempotency_key).toMatch(/^[0-9a-f-]{36}$/);
    expect(bodies[1].idempotency_key).toBe(bodies[0].idempotency_key);
    expect(bodies[1]).toMatchObject({
      entry_type: 'adjustment',
      kind: 'adjustment',
      points: -5,
      public_description: 'Correction',
      internal_reason: 'Duplicate award removed',
    });
  });

  it('checks the reason locally and shows a server error without closing', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      Response.json(
        { error: 'contribution_total_negative', description: 'Negative.', errors: { total_after: -3 } },
        { status: 409 },
      ),
    );
    const onDone = vi.fn();
    render(
      <MemoryRouter>
        <EntryDialog memberId="member-1" memberName="Minh" onClose={() => {}} onDone={onDone} />
      </MemoryRouter>,
    );
    fireEvent.change(screen.getByLabelText(/^Points/), { target: { value: '10' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save entry' }));
    expect(await screen.findByText('Enter an internal reason of 5 to 1000 characters.')).toBeInTheDocument();
    expect(globalThis.fetch).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText(/Internal reason/), { target: { value: 'Thanked by the team' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save entry' }));
    expect(
      await screen.findByText('This change would leave the member with a negative all-time total.'),
    ).toBeInTheDocument();
    expect(onDone).not.toHaveBeenCalled();
  });
});
