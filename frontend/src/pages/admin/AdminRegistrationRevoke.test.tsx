import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { formatEventDateTime } from '../../lib/format';
import { AdminRegistrationDetailPage } from './AdminRegistrationDetailPage';
import type { AdminRegistrationView } from '../../types/api';

const registered: AdminRegistrationView = {
  id: 'reg-1',
  status: 'registered',
  effective_status: 'registered',
  pending_age_seconds: null,
  applied_at: '2026-12-01T00:00:00Z',
  registered_at: '2026-12-02T00:00:00Z',
  cancelled_at: null,
  applicant: {
    id: 'user-1', name: 'Tran Minh', email: 'minh@example.test', status: 'active', occupation_status: 'working',
    school_name: null, job_title: 'Engineer', company_name: null, cloud_experience_band: '1_3',
    linkedin_url: 'https://www.linkedin.com/in/minh', facebook_url: 'https://www.facebook.com/minh',
  },
  event: { id: 'ev-1', title: 'Cloud day', status: 'published', starts_at: '2027-01-01T00:00:00Z', capacity: 1, registered_count: 1, seats_remaining: 0 },
  applicant_attendance: { checked_in_count: 0, tracked_completed_registered_count: 0, no_show_count: 0, cancelled_after_approval: 0, admin_revoked: 0 },
  application: null,
  review: { can_approve: false, can_reject: false, approve_blocked_reason: null },
};

beforeEach(() => {
  setCsrfToken('csrf-admin');
});

afterEach(() => { cleanup(); clearCsrfToken(); vi.restoreAllMocks(); });

describe('admin revoke of a registered attendee', () => {
  it('requires a note, posts it to the revoke endpoint and shows the updated status', async () => {
    const calls: { url: string; method: string; body: string | null }[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      calls.push({ url, method: init?.method ?? 'GET', body: typeof init?.body === 'string' ? init.body : null });
      const body = url.endsWith('/revoke') ? { ...registered, status: 'revoked', effective_status: 'revoked' } : registered;
      return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations/reg-1']}><Routes>
      <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
    </Routes></MemoryRouter>);

    const button = await screen.findByRole('button', { name: 'Revoke attendance' });
    const inspector = screen.getByRole('complementary', { name: 'Applicant Tran Minh' });
    expect(within(inspector).getByText(formatEventDateTime(registered.applied_at))).toBeInTheDocument();
    fireEvent.click(button);
    expect(calls.some((call) => call.url.endsWith('/revoke'))).toBe(false);
    fireEvent.change(screen.getByLabelText(/Revocation note/), { target: { value: 'No longer eligible' } });
    fireEvent.click(button);
    await waitFor(() => expect(calls.some((call) => call.url.endsWith('/revoke') && call.method === 'POST')).toBe(true));
    expect(JSON.parse(calls.find((call) => call.url.endsWith('/revoke'))!.body!)).toEqual({ review_note: 'No longer eligible' });
    expect(await screen.findByText(/nobody was promoted automatically/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Revoke attendance' })).not.toBeInTheDocument();
  });
});
