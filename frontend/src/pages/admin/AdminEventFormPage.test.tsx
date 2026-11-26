import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminEventFormPage } from './AdminEventFormPage';
import { clearCsrfToken } from '../../lib/csrf';
import type { AdminEventView } from '../../types/api';

const event: AdminEventView = {
  id: 'edit-event', title: 'Curated cloud day', description: 'Description', status: 'draft',
  selection_criteria_note: 'Hands-on cloud experience first',
  starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Main hall', venue_address: null, online_url: null },
  capacity: 80, registered_count: 0, seats_remaining: 80,
  registration_opens_at: '2026-12-10T02:00:00Z', registration_closes_at: '2026-12-16T02:00:00Z',
  registration_window: { opens_at: '2026-12-10T02:00:00Z', closes_at: '2026-12-16T02:00:00Z', is_open: false },
  speaker_application_window: { enabled: false, is_open: false, closes_at: null },
  speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
  banner_version: '0', banner: null,
  published_at: null, cancelled_at: null, cancellation_reason: null,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', viewer: null,
  venue_capacity_limit: 120, stale_pending_count: 0, pending_application_count: 0, finalized_at: null,
  has_recap: false, has_recording: false, recap_markdown: null, recording_url: null,
  series: null, topic_tags: [], qa_enabled: true, qa_require_check_in: false,
  intake_questions: [],
};

afterEach(() => { cleanup(); vi.restoreAllMocks(); clearCsrfToken(); });

describe('AdminEventFormPage edit mode', () => {
  it('loads the event from the admin endpoint and fills the form', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      new Response(JSON.stringify(event), { status: 200, headers: { 'Content-Type': 'application/json' } }));
    render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    expect(await screen.findByLabelText(/Event name/)).toHaveValue('Curated cloud day');
    expect(screen.getByLabelText(/Target capacity/)).toHaveValue(80);
    const urls = fetchSpy.mock.calls.map(([input]) => String(input));
    expect(urls.some((url) => url.endsWith('/api/v1/admin/events/edit-event'))).toBe(true);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows the shared checkbox indicator when proposals are enabled', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify(event)));
    render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    const checkbox = await screen.findByRole('checkbox', { name: /Allow users to submit speaker proposals/ });
    expect(checkbox).not.toBeChecked();
    fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();
    expect(checkbox.querySelector('svg')).toBeInTheDocument();
  });

  it('gives the registration opening and deadline inputs distinct ids and labels', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      new Response(JSON.stringify(event), { status: 200, headers: { 'Content-Type': 'application/json' } }));
    const { container } = render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    const opens = await screen.findByLabelText(/Registration opens/);
    const closes = screen.getByLabelText(/Registration deadline/);
    expect(opens).not.toBe(closes);
    expect(opens.id).not.toBe(closes.id);
    const ids = Array.from(container.querySelectorAll('[id]')).map((node) => node.id);
    expect(ids.filter((id, index) => ids.indexOf(id) !== index)).toEqual([]);
  });
});
