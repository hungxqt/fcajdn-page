import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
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
  event: { id: 'ev-1', title: 'Cloud day', status: 'published', starts_at: '2027-01-01T00:00:00Z', capacity: 1, registered_count: 1, seats_remaining: 0 },
  applicant_attendance: { checked_in_count: 0, tracked_completed_registered_count: 0, no_show_count: 0, cancelled_after_approval: 0, admin_revoked: 0 },
  application: null,
  has_checked_in: false,
  review: { can_approve: true, can_reject: true, can_revoke: true, approve_blocked_reason: null, reject_blocked_reason: null, revoke_blocked_reason: null },
  active_restriction: null,
};

beforeEach(() => {
  setCsrfToken('csrf-admin');
});

afterEach(() => { cleanup(); clearCsrfToken(); vi.restoreAllMocks(); });

describe('queue quick approve above the capacity target', () => {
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
      return new Response(JSON.stringify({ data: [item], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 } }), { status: 200, headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations']}><Routes>
      <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
    </Routes></MemoryRouter>);

    fireEvent.click((await screen.findAllByRole('button', { name: 'Quick approve' }))[0]);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/exceeds the event target or venue limit/i)).toBeInTheDocument();
    expect(approvals).toEqual([{ confirm_over_limit: false }]);
    expect(screen.queryByText('Confirm this action before continuing.')).not.toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm approval' }));
    await waitFor(() => expect(approvals).toEqual([{ confirm_over_limit: false }, { confirm_over_limit: true }]));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText(/Approved the attendance application from Tran Minh/)).toBeInTheDocument();
  });
});
