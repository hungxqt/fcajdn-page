import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import App from '../../App';
import { AdminParticipationTrackingPage } from './AdminParticipationTrackingPage';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe('AdminParticipationTrackingPage', () => {
  const issue = {
    event_id: 'ev-1', title: 'Cloud day', participation_type: 'attendee', outcome: 'no_show',
    starts_at: '2027-01-01T00:00:00Z',
  };
  const healthy = { ...issue, event_id: 'ev-2', title: 'Successful workshop', outcome: 'participated' };
  const row = {
    id: 'u1', name: 'Tran Minh', email: 'minh@example.test',
    cancelled_after_approval: 2, admin_revoked: 1, no_shows: 3,
    last_events: [healthy, issue], problem_events: [issue],
  };
  const meta = { page: 1, page_size: 20, total_items: 1, total_pages: 1 };
  function mockTracking(handler: (params: URLSearchParams) => object) {
    return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => new Response(
      JSON.stringify(handler(new URL(String(input), 'https://example.test').searchParams)),
      { headers: { 'Content-Type': 'application/json' } },
    ));
  }

  it('shows all metrics without a table at 390 px and keeps recent events available', async () => {
    vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
      matches: query === '(max-width: 1023px)',
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })));
    mockTracking(() => ({ data: [row], meta }));

    render(<AdminParticipationTrackingPage />);

    const card = await screen.findByRole('article');
    expect(screen.queryByRole('table')).toBeNull();
    expect(within(card).getByRole('heading', { name: 'Tran Minh' })).toBeInTheDocument();
    expect(within(card).getByText('Cancellations after approval').nextElementSibling).toHaveTextContent('2');
    expect(within(card).getByText('Admin revokes').nextElementSibling).toHaveTextContent('1');
    expect(within(card).getByText('No-shows').nextElementSibling).toHaveTextContent('3');
    const visibleIssue = within(card).getAllByTitle('Cloud day')[0];
    expect(visibleIssue).toBeVisible();
    expect(visibleIssue).toHaveClass('truncate');
    expect(visibleIssue.closest('li')).toHaveTextContent('No-show');
    expect(visibleIssue.closest('li')?.querySelector('time')).toHaveAttribute('datetime', issue.starts_at);
    const summary = within(card).getByText('Last 5 events');
    expect(summary.parentElement).not.toHaveAttribute('open');
    expect(within(card).getByText(healthy.title).closest('details')).toBe(summary.parentElement);
    fireEvent.click(summary);
    expect(summary.parentElement).toHaveAttribute('open');
    expect(within(card).getByText(healthy.title)).toBeVisible();
  });

  it('explains the issue-only empty state and can include people without issues', async () => {
    const fetch = mockTracking((params) => ({
      data: params.has('include_without_issues') ? [row] : [], meta,
    }));
    render(<AdminParticipationTrackingPage />);
    expect(await screen.findByText('No one has cancellations, revokes or no-shows.')).toBeInTheDocument();
    expect(fetch.mock.calls[0][0]).not.toContain('include_without_issues');
    fireEvent.click(screen.getByRole('button', { name: 'Include everyone' }));
    expect(await screen.findByText(row.name)).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Include people without issues' })).toBeChecked();
    expect(fetch.mock.lastCall?.[0]).toContain('include_without_issues=true');
  });

  it('paginates at the server and resets to page one when changing the revoke sort', async () => {
    const fetch = mockTracking((params) => ({
      data: [row], meta: { ...meta, page: Number(params.get('page')), total_items: 21, total_pages: 2 },
    }));
    render(<AdminParticipationTrackingPage />);
    const [top, bottom] = await screen.findAllByRole('navigation', { name: 'Pagination' });
    const table = screen.getByRole('table');
    expect(top.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());
    await waitFor(() => expect(fetch.mock.lastCall?.[0]).toContain('page=2'));
    expect(fetch.mock.lastCall?.[0]).toContain('page_size=20');
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: '-admin_revoked' } });
    await waitFor(() => expect(fetch.mock.lastCall?.[0]).toContain('sort=-admin_revoked'));
    expect(fetch.mock.lastCall?.[0]).toContain('page=1');
  });

  it('emphasizes positive metrics and keeps zero counts muted', async () => {
    mockTracking(() => ({ data: [{ ...row, cancelled_after_approval: 0 }], meta }));
    render(<AdminParticipationTrackingPage />);
    const table = await screen.findByRole('table');
    expect(within(table).getByText('0')).toHaveClass('text-text-muted');
    expect(within(table).getByText('3')).toHaveClass('font-semibold', 'text-text-strong');
  });

  it('renders repeated rows for the same event and participation type without duplicate React keys', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const event = { event_id: 'ev-1', title: 'Cloud day', status: 'published', participation_type: 'attendee', participation_status: 'registered', starts_at: '2027-01-01T00:00:00Z', outcome: 'participated' };
    mockTracking(() => ({
      data: [{ ...row, problem_events: [], last_events: [event, { ...event, participation_status: 'rejected' }] }], meta,
    }));
    render(<AdminParticipationTrackingPage />);
    expect(await screen.findAllByText('Cloud day')).toHaveLength(2);
    expect(consoleError.mock.calls.some((call) => String(call[0]).includes('same key'))).toBe(false);
  });
});

it('updates the title from Analytics to Participation tracking while loading and restores it on Back', async () => {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const { pathname } = new URL(String(input), 'https://example.test');
    if (pathname === '/api/v1/me') {
      return Response.json({ id: 'admin', name: 'Admin', role: 'admin', status: 'active', email_verified: true });
    }
    if (pathname === '/api/v1/admin/participation-tracking') return new Promise<Response>(() => {});
    return Response.json({}, { status: 404 });
  });
  const router = createMemoryRouter([{ path: '*', element: <App /> }], {
    initialEntries: ['/admin/analytics'],
  });
  render(<RouterProvider router={router} />);
  await screen.findByRole('heading', { name: 'Longitudinal analytics' });
  expect(document.title).toBe('Analytics overview — FCAJ Da Nang');

  fireEvent.click(screen.getAllByRole('link', { name: 'Participation tracking' })[0]);
  await screen.findByText('Loading participation history...');
  expect(document.title).toBe('Participation tracking — FCAJ Da Nang');

  await act(() => router.navigate(-1));
  await screen.findByRole('heading', { name: 'Longitudinal analytics' });
  expect(document.title).toBe('Analytics overview — FCAJ Da Nang');
});
