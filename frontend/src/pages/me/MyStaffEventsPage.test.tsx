import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { useOptionalAuth } from '../../context/AuthContext';
import type { StaffEventSummaryView } from '../../types/api';
import { MyStaffEventsPage } from './MyStaffEventsPage';

vi.mock('../../context/AuthContext', () => ({ useOptionalAuth: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const assignment: StaffEventSummaryView = {
  id: 'event-1', title: 'Cloud Day', status: 'published',
  starts_at: '2027-01-20T02:00:00Z', ends_at: '2027-01-20T04:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'online', venue_name: null, venue_address: null },
  capacity: 50, banner_version: '0', banner: null, staff_role: 'check_in_staff',
  assigned_at: '2026-12-01T00:00:00Z', pending_application_count: null,
};

it.each([false, true])('distinguishes filtered assignments from a new roster (admin=%s)', async (isAdmin) => {
  vi.mocked(useOptionalAuth).mockReturnValue({ isAdmin } as ReturnType<typeof useOptionalAuth>);
  let hasAssignment = true;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'http://localhost');
    const data = hasAssignment && !url.searchParams.has('status') ? [assignment] : [];
    return Response.json({ data, meta: { page: 1, page_size: 20, total_items: data.length, total_pages: 1 } });
  });
  render(<MemoryRouter initialEntries={['/me/staff-events']}><MyStaffEventsPage /></MemoryRouter>);

  expect(await screen.findByRole('link', { name: 'Open check-in' })).toHaveAttribute('href', '/admin/check-in?event_id=event-1');
  const timeframe = screen.getByRole('combobox', { name: 'Filter by timeframe' });
  fireEvent.change(timeframe, { target: { value: 'past' } });
  expect(await screen.findByText('No staff assignments match your filters')).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: /Browse events|Manage events/ })).toBeNull();

  fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
  expect(await screen.findByRole('link', { name: 'Cloud Day' })).toBeInTheDocument();
  fireEvent.change(timeframe, { target: { value: 'past' } });
  const clear = await screen.findByRole('button', { name: 'Clear filters' });
  hasAssignment = false;
  fireEvent.click(clear);
  expect(await screen.findByText('No staff assignments yet')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: isAdmin ? 'Manage events' : 'Browse events' }))
    .toHaveAttribute('href', isAdmin ? '/admin/events' : '/events');
});
