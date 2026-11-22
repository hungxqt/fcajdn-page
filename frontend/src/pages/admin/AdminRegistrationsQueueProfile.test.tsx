import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminRegistrationsQueuePage } from './AdminRegistrationsQueuePage';
import type { AdminRegistrationView } from '../../types/api';

const item: AdminRegistrationView = {
  id: 'reg-1',
  status: 'pending',
  effective_status: 'pending',
  pending_since: '2026-12-01T00:00:00Z',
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
  application: null,
  review: { can_approve: true, can_reject: true, approve_blocked_reason: null },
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

    expect(await screen.findAllByText('Student at Uni X')).not.toHaveLength(0);
    expect(screen.getAllByText('1–3 years of cloud experience')).not.toHaveLength(0);
    const linkedin = screen.getAllByRole('link', { name: /LinkedIn/ })[0];
    expect(linkedin).toHaveAttribute('href', 'https://www.linkedin.com/in/minh');
    expect(linkedin).toHaveAttribute('target', '_blank');
    expect(linkedin).toHaveAttribute('rel', 'noopener noreferrer');
    const facebook = screen.getAllByRole('link', { name: /Facebook/ })[0];
    expect(facebook).toHaveAttribute('rel', 'noopener noreferrer');

    fireEvent.change(screen.getByLabelText('Occupation'), { target: { value: 'student' } });
    await waitFor(() => expect(urls.some((url) => url.includes('occupation_status=student'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Profile links'), { target: { value: 'true' } });
    await waitFor(() => expect(urls.some((url) => url.includes('has_links=true'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'links_first' } });
    await waitFor(() => expect(urls.some((url) => url.includes('sort=links_first'))).toBe(true));
  });
});
