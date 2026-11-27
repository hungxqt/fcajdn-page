import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminRegistrationsQueuePage } from './AdminRegistrationsQueuePage';
import type { AdminRegistrationView } from '../../types/api';

const item: AdminRegistrationView = {
  id: 'reg-1',
  status: 'pending',
  effective_status: 'pending',
  pending_age_seconds: 3600,
  applied_at: '2026-12-01T00:00:00Z',
  registered_at: null,
  cancelled_at: null,
  applicant: {
    id: 'user-1',
    name: 'Tran Minh',
    email: 'minh@example.test',
    status: 'active',
    occupation_status: 'student',
    school_name: 'Uni X',
    job_title: null,
    company_name: null,
    cloud_experience_band: '1_3',
    linkedin_url: 'https://www.linkedin.com/in/minh',
    facebook_url: 'https://www.facebook.com/minh',
  },
  event: {
    id: 'ev-1', title: 'Cloud day', status: 'published', starts_at: '2027-01-01T00:00:00Z',
    capacity: 10, registered_count: 2, seats_remaining: 8,
  },
  applicant_attendance: { checked_in_count: 0, tracked_completed_registered_count: 0, no_show_count: 0, cancelled_after_approval: 0, admin_revoked: 0 },
  application: null,
  has_checked_in: false,
  review: { can_approve: true, can_reject: true, can_revoke: true, approve_blocked_reason: null, reject_blocked_reason: null, revoke_blocked_reason: null },
  active_restriction: null,
};

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('admin review queue applicant profile', () => {
  it('shows the profile with safe external links and sends the profile filters', async () => {
    const urls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      urls.push(String(input));
      return new Response(JSON.stringify({
        data: [item], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
      }), { status: 200, headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations']}><Routes>
      <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
    </Routes></MemoryRouter>);

    const nameButton = await screen.findByRole('button', { name: item.applicant.name });
    // The queue table stays compact: no profile column, no links until the dialog is opened.
    expect(screen.queryByRole('columnheader', { name: 'Profile' })).toBeNull();
    expect(screen.queryByText('Student at Uni X')).toBeNull();
    expect(screen.queryByRole('link', { name: /LinkedIn/ })).toBeNull();

    fireEvent.click(nameButton);
    const dialog = await screen.findByRole('dialog', { name: 'Applicant profile' });
    expect(within(dialog).getByText('Student at Uni X')).toBeInTheDocument();
    expect(within(dialog).getByText('1–3 years of cloud experience')).toBeInTheDocument();
    const linkedin = within(dialog).getByRole('link', { name: /LinkedIn/ });
    expect(linkedin).toHaveAttribute('href', 'https://www.linkedin.com/in/minh');
    expect(linkedin).toHaveAttribute('target', '_blank');
    expect(linkedin).toHaveAttribute('rel', 'noopener noreferrer');
    const facebook = within(dialog).getByRole('link', { name: /Facebook/ });
    expect(facebook).toHaveAttribute('rel', 'noopener noreferrer');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Applicant profile' })).toBeNull());

    fireEvent.change(screen.getByLabelText('Occupation'), { target: { value: 'student' } });
    await waitFor(() => expect(urls.some((url) => url.includes('occupation_status=student'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Profile links'), { target: { value: 'true' } });
    await waitFor(() => expect(urls.some((url) => url.includes('has_links=true'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'links_first' } });
    await waitFor(() => expect(urls.some((url) => url.includes('sort=links_first'))).toBe(true));
  });
});
