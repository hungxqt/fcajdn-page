import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminRegistrationDetailPage } from './AdminRegistrationDetailPage';
import { AdminRegistrationsQueuePage } from './AdminRegistrationsQueuePage';
import type { AdminRegistrationView } from '../../types/api';

const item: AdminRegistrationView = {
  id: 'reg-1', status: 'pending', effective_status: 'pending', pending_age_seconds: 60,
  applied_at: '2026-12-01T00:00:00Z', registered_at: null, cancelled_at: null,
  applicant: {
    id: 'user-1', name: 'Tran Minh', email: 'minh@example.test', status: 'active', occupation_status: 'working',
    school_name: null, job_title: 'Engineer', company_name: null, cloud_experience_band: '1_3',
    linkedin_url: 'https://www.linkedin.com/in/minh', facebook_url: 'https://www.facebook.com/minh',
  },
  event: { id: 'ev-1', title: 'Cloud day', status: 'published', starts_at: new Date(Date.now() + 86_400_000).toISOString(), capacity: 1, registered_count: 1, seats_remaining: 0 },
  applicant_attendance: { checked_in_count: 0, tracked_completed_registered_count: 0, no_show_count: 0, cancelled_after_approval: 0, admin_revoked: 0 },
  application: null,
  has_checked_in: false,
  review: { can_approve: true, can_reject: true, can_revoke: true, approve_blocked_reason: null, reject_blocked_reason: null, revoke_blocked_reason: null },
  active_restriction: null,
};

beforeEach(() => {
  setCsrfToken('csrf-admin');
});

afterEach(() => { cleanup(); clearCsrfToken(); vi.useRealTimers(); vi.restoreAllMocks(); });

function renderRegistrationDetail() {
  return render(<MemoryRouter initialEntries={['/admin/registrations/reg-1']}><Routes>
    <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
  </Routes></MemoryRouter>);
}

describe('queue review above the capacity target', () => {
  it('asks for confirmation on 409 confirmation_required and then approves with confirm_over_limit', async () => {
    const approvals: unknown[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.endsWith('/approve')) {
        const body = JSON.parse(String(init?.body));
        approvals.push(body);
        return body.confirm_over_limit
          ? new Response(JSON.stringify({ ...item, status: 'registered' }), { status: 200, headers: { 'Content-Type': 'application/json' } })
          : new Response(JSON.stringify({ error: 'confirmation_required', description: 'Confirm this action before continuing.' }), { status: 409, headers: { 'Content-Type': 'application/json' } });
      }
      if (url.endsWith('/reg-1')) {
        return Response.json(item);
      }
      return new Response(JSON.stringify({ data: [item], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 } }), { status: 200, headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations']}><Routes>
      <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
      <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
    </Routes></MemoryRouter>);

    fireEvent.click(await screen.findByRole('button', { name: 'Review application from Tran Minh' }));
    expect(await screen.findByRole('link', { name: 'Back to queue' })).toHaveAttribute('href', '/admin/registrations');
    expect(approvals).toEqual([]);
    const approve = screen.getByRole('button', { name: 'Approve application' });
    fireEvent.click(approve);
    await screen.findByText(/the target or venue limit would be exceeded/i);
    expect(approvals).toEqual([{ confirm_over_limit: false }]);
    expect(approve).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: /^Cancel$/ }));
    expect(screen.queryByRole('button', { name: 'Confirm approval' })).toBeNull();
    expect(screen.queryByText(/the target or venue limit would be exceeded/i)).not.toBeInTheDocument();
    expect(approvals).toHaveLength(1);
    fireEvent.click(approve);
    fireEvent.click(await screen.findByRole('button', { name: 'Confirm approval' }));
    await waitFor(() => expect(approvals).toEqual([
      { confirm_over_limit: false }, { confirm_over_limit: false }, { confirm_over_limit: true },
    ]));
    expect(await screen.findByText(/Attendance application approved/)).toBeInTheDocument();
  });

  it.each([
    { label: 'still eligible', refreshed: item, enabled: true },
    { label: 'permission revoked', refreshed: { ...item, review: { ...item.review, can_approve: false } }, enabled: false },
    { label: 'event already started', refreshed: { ...item, event: { ...item.event, starts_at: new Date(Date.now() - 60_000).toISOString() } }, enabled: false },
    { label: 'application already approved', refreshed: { ...item, status: 'registered' }, enabled: false },
    { label: 'event unpublished', refreshed: { ...item, event: { ...item.event, status: 'draft' } }, enabled: false },
  ])('clears the confirmation after a conflicting 409 with $label on reload', async ({ refreshed, enabled }) => {
    const approvals: boolean[] = [];
    let loads = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      if (String(input).endsWith('/approve')) {
        const { confirm_over_limit } = JSON.parse(String(init?.body));
        approvals.push(confirm_over_limit);
        return Response.json({ error: confirm_over_limit ? 'conflict' : 'confirmation_required' }, { status: 409 });
      }
      loads += 1;
      return Response.json(loads === 1 ? item : refreshed);
    });

    renderRegistrationDetail();
    fireEvent.click(await screen.findByRole('button', { name: 'Approve application' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Confirm approval' }));
    await waitFor(() => expect(loads).toBe(2));
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Confirm approval' })).not.toBeInTheDocument();
      const approve = screen.queryByRole('button', { name: 'Approve application' });
      if (enabled) expect(approve).toBeEnabled();
      else if (approve) expect(approve).toBeDisabled();
    });
    expect(approvals).toEqual([false, true]);
    if (enabled) {
      fireEvent.click(screen.getByRole('button', { name: 'Approve application' }));
      expect(await screen.findByRole('button', { name: 'Confirm approval' })).toBeEnabled();
      expect(approvals).toEqual([false, true, false]);
    }
  });

  it('disables a visible confirmation when the event starts while details are open', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
    const startsAt = new Date(Date.now() + 60_000).toISOString();
    const approve = vi.fn(() => Response.json({ error: 'confirmation_required' }, { status: 409 }));
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      String(input).endsWith('/approve')
        ? approve()
        : Response.json({ ...item, event: { ...item.event, starts_at: startsAt } }),
    );
    await act(async () => { renderRegistrationDetail(); });
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Approve application' })); });
    const confirm = screen.getByRole('button', { name: 'Confirm approval' });
    expect(confirm).toBeEnabled();
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);
    expect(approve).toHaveBeenCalledTimes(1);
  });
});
