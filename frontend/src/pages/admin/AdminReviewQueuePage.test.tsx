import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import type { AdminSpeakerSubmissionSummaryView } from '../../types/api';
import { AdminReviewQueuePage } from './AdminReviewQueuePage';

function row(status: AdminSpeakerSubmissionSummaryView['status'], eventStatus: 'published' | 'completed', title: string) {
  return {
    id: title, status, topic_title: title,
    effective_status: eventStatus === 'completed' ? 'event_completed' : status,
    event: { id: 'e1', title: 'Cloud day', status: eventStatus },
    applicant: { name: 'Tran Minh', email: 'minh@example.test' },
    tags: [], submitted_at: '2026-10-01T00:00:00Z', has_file: false,
  };
}

function renderQueue(path: string, mobile = false, empty = false) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: mobile, media: query, onchange: null, addListener: vi.fn(), removeListener: vi.fn(),
    addEventListener: vi.fn(), removeEventListener: vi.fn(), dispatchEvent: vi.fn(),
  }));
  const queries: URLSearchParams[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const { searchParams } = new URL(String(input), 'http://localhost');
    queries.push(searchParams);
    const page = Number(searchParams.get('page'));
    const data = empty ? [] : searchParams.has('reviewable')
      ? [row(page === 1 ? 'pending' : 'revision_requested', 'published', 'Reviewable page ' + page)]
      : [
        row('pending', 'completed', 'Unreviewed proposal'),
        row('revision_requested', 'completed', 'Proposal with changes requested'),
        row('approved', 'completed', 'Approved proposal'),
      ].filter((item) => !searchParams.has('status') || item.status === searchParams.get('status'));
    return Response.json({ data, meta: { page, page_size: 20, total_items: 21, total_pages: 2 } });
  });
  render(<MemoryRouter initialEntries={[path]}><AdminReviewQueuePage /></MemoryRouter>);
  return queries;
}

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it('defaults to the server filter and keeps both pagers in sync', async () => {
  const queries = renderQueue('/admin/review?event_id=e1&q=cloud&sort=-submitted_at');
  const heading = screen.getByRole('heading', { name: 'Speaker review queue' });
  const scrollIntoView = vi.fn();
  heading.scrollIntoView = scrollIntoView;

  expect(await screen.findByRole('link', { name: 'View and review' })).toBeInTheDocument();
  expect(screen.getByRole('combobox', { name: 'Status' })).toHaveDisplayValue('Can review');
  expect(Object.fromEntries(queries[0])).toEqual({
    reviewable: 'true', event_id: 'e1', q: 'cloud', sort: '-submitted_at', page: '1', page_size: '20',
  });
  expect(screen.getByText('Cloud day', { selector: 'strong' })).toBeInTheDocument();
  const top = screen.getByRole('navigation', { name: 'Top pagination' });
  const bottom = screen.getByRole('navigation', { name: 'Pagination' });
  expect(within(top).getByText('Page 1/2 · 21 records')).toBeInTheDocument();
  fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
  await waitFor(() => expect(heading).toHaveFocus());
  expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });
  expect(within(top).getByText('Page 2/2 · 21 records')).toBeInTheDocument();
  expect(within(bottom).getByText('Page 2/2 · 21 records')).toBeInTheDocument();

  const status = screen.getByRole('combobox', { name: 'Status' });
  fireEvent.change(status, { target: { value: 'all' } });
  await waitFor(() => expect(queries.at(-1)?.get('page')).toBe('1'));
  expect(queries.at(-1)?.has('status')).toBe(false);
  expect(queries.at(-1)?.has('reviewable')).toBe(false);

  fireEvent.change(status, { target: { value: 'can_review' } });
  await waitFor(() => expect(queries.at(-1)?.get('reviewable')).toBe('true'));
});

it.each([false, true])('keeps pending links and shows the history status (mobile %s)', async (mobile) => {
  const queries = renderQueue('/admin/review?status=pending', mobile);
  expect(await screen.findByText('Event ended · proposal not reviewed')).toBeInTheDocument();
  expect(screen.getByRole('combobox', { name: 'Status' })).toHaveDisplayValue('Pending review');
  expect(queries[0].get('status')).toBe('pending');
  expect(queries[0].has('reviewable')).toBe(false);
  expect(screen.queryByRole('link', { name: 'View and review' })).not.toBeInTheDocument();

  fireEvent.change(screen.getByRole('combobox', { name: 'Status' }), { target: { value: 'all' } });
  expect(await screen.findByText('Event ended · changes requested')).toBeInTheDocument();
  expect(screen.getByText('Event completed')).toBeInTheDocument();
});

it('expands an empty reviewable scope while keeping the selected event and search', async () => {
  const queries = renderQueue('/admin/review?event_id=missing&q=cloud&sort=-submitted_at&page=2', true, true);
  const show = await screen.findByRole('button', { name: 'Show all statuses' });
  expect(screen.getByText('Selected event')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Clear event filter' })).toBeInTheDocument();
  fireEvent.click(show);
  await waitFor(() => expect(Object.fromEntries(queries.at(-1)!)).toEqual({
    event_id: 'missing', q: 'cloud', sort: '-submitted_at', page: '1', page_size: '20',
  }));
  expect(screen.queryByRole('button', { name: 'Show all statuses' })).toBeNull();
});
