import { Suspense } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { matchRoutes, MemoryRouter } from 'react-router-dom';
import { pageRoutes } from '../../../routes';
import type { EventOverlapResponse } from '../../../types/generated/EventOverlapResponse';

const auth = vi.hoisted(() => ({ isAdmin: true, user: { id: 'me', mfa_enabled: true } }));
vi.mock('../../../context/AuthContext', () => ({ useAuth: () => auth }));

const path = '/admin/analytics/compare';
const a = {
  id: 'a', title: 'Cloud Lab', status: 'completed', starts_at: '2025-07-01T01:00:00Z',
  ends_at: '2025-07-01T02:00:00Z', has_check_ins: true,
} as const;
const b = {
  id: 'b', title: 'Data Day', status: 'published', starts_at: '2025-08-01T01:00:00Z',
  ends_at: '2099-08-01T02:00:00Z', has_check_ins: true,
} as const;
const report: EventOverlapResponse = {
  events: { a, b },
  summary: { a_total: 26, b_total: 24, both: 21, a_only: 5, b_only: 3 },
  data: [{ id: 'u/1', name: 'Lê An', masked_email: 'l***@example.test' }],
  meta: { page: 1, page_size: 20, total_pages: 2, total_items: 21 },
};

function json(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

function setup(compare: (params: URLSearchParams) => Response | Promise<Response> = () => json(report)) {
  const requests: URLSearchParams[] = [];
  const fetch = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'http://localhost');
    const params = url.searchParams;
    if (url.pathname === '/api/v1/admin/analytics/event-overlap') {
      requests.push(params);
      return compare(params);
    }
    if (url.pathname === '/api/v1/admin/events') {
      const completed = params.get('status') === 'completed';
      const page = Number(params.get('page'));
      const older = { ...a, id: 'c', title: 'Older event' };
      return json({
        data: completed ? [page === 1 ? a : older] : [b],
        meta: { page, page_size: 4, total_items: completed ? 5 : 1, total_pages: completed ? 2 : 1 },
      });
    }
    throw new Error('Unexpected request ' + url.pathname);
  });
  const route = matchRoutes(pageRoutes, path)?.at(-1)?.route;
  render(
    <MemoryRouter initialEntries={[path]}>
      <Suspense>{route?.element}</Suspense>
    </MemoryRouter>,
  );
  return { requests, fetch };
}

async function chooseBoth() {
  fireEvent.click(await screen.findByRole('button', { name: 'Choose event A' }));
  fireEvent.click(await screen.findByRole('button', { name: /Cloud Lab/ }));
  fireEvent.click(screen.getByRole('button', { name: 'Choose event B' }));
  expect(await screen.findByRole('button', { name: /Cloud Lab/ })).toBeDisabled();
  fireEvent.click(await screen.findByRole('button', { name: /Data Day/ }));
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  auth.isAdmin = true;
});

describe('Compare events', () => {
  it('denies a non-admin including an event organizer before fetching anything', () => {
    auth.isAdmin = false;
    const { fetch } = setup();
    expect(screen.getByText('Access denied')).toBeInTheDocument();
    expect(fetch).not.toHaveBeenCalled();
  });

  it('searches both eligible statuses and pages through older events', async () => {
    const { fetch, requests } = setup();
    fireEvent.click(await screen.findByRole('button', { name: 'Choose event A' }));
    const search = screen.getByRole('searchbox', { name: 'Search events' });
    fireEvent.change(search, { target: { value: 'Đ' } });
    expect(screen.getByText(/at least two characters/)).toBeInTheDocument();
    fireEvent.change(search, { target: { value: 'Đà Nẵng' } });
    fireEvent.click(await screen.findByRole('button', { name: 'Next' }));
    fireEvent.click(await screen.findByRole('button', { name: /Older event/ }));
    const params = fetch.mock.calls.map(([url]) => new URL(String(url), 'http://localhost').searchParams);
    expect(params.filter((q) => q.get('q') === 'Đà Nẵng').map((q) => q.get('status')))
      .toEqual(expect.arrayContaining(['published', 'completed']));
    expect(params.at(-1)?.get('page')).toBe('2');
    expect(screen.getByText('Older event')).toBeInTheDocument();
    expect(requests).toHaveLength(0);
  });

  it('loads masked profile links and counts, switches segments, resets pagination and swaps events', async () => {
    const user = userEvent.setup();
    const { requests } = setup((params) => {
      const page = Number(params.get('page'));
      if (page === 2) return json({
        ...report, meta: { ...report.meta, page }, data: [{ ...report.data[0], name: 'Last user' }],
      });
      return json(report);
    });
    await chooseBoth();
    expect(await screen.findByRole('link', { name: 'Lê An' })).toHaveAttribute('href', '/admin/users/u%2F1');
    expect(screen.getByText('l***@example.test')).toBeInTheDocument();
    expect(screen.getByText(/event is in progress/)).toBeInTheDocument();
    expect(screen.getByText('26 attendees')).toBeInTheDocument();
    expect(screen.getByText('24 attendees')).toBeInTheDocument();
    expect(Object.fromEntries(requests[0])).toEqual({
      event_a: 'a', event_b: 'b', basis: 'checked_in', segment: 'both', page: '1', page_size: '20',
    });
    expect(screen.getByRole('tab', { name: 'Both events 21' })).toHaveAttribute('aria-selected', 'true');
    const bottom = screen.getAllByRole('navigation', { name: 'Pagination' })[1];
    await user.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('Last user')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Top pagination, page 2 of 2' })).toHaveFocus();
    await user.click(screen.getByRole('tab', { name: 'Only A 5' }));
    await screen.findByText('Lê An');
    expect(Object.fromEntries(requests.at(-1)!)).toMatchObject({ segment: 'a_only', page: '1' });
    await user.click(screen.getByRole('tab', { name: 'Only B 3' }));
    await screen.findByText('Lê An');
    expect(requests.at(-1)?.get('segment')).toBe('b_only');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Compare by' }), 'registered');
    await screen.findByText('Lê An');
    expect(requests.at(-1)?.get('basis')).toBe('registered');
    await user.click(screen.getByRole('button', { name: 'Swap events' }));
    await waitFor(() => expect(Object.fromEntries(requests.at(-1)!)).toMatchObject({
      event_a: 'b', event_b: 'a', page: '1', segment: 'b_only', basis: 'registered',
    }));
  });

  it('discards stale responses, warns for missing check-ins and handles empty, error and retry', async () => {
    let resolve!: (response: Response) => void;
    const pending = new Promise<Response>((finish) => { resolve = finish; });
    const { requests } = setup((params) => {
      if (params.get('basis') === 'registered') return pending;
      if (requests.length === 4) return json({ error: { code: 'not_found' } }, 404);
      return json({
        ...report, events: { a: { ...a, has_check_ins: false }, b }, data: [],
        summary: { a_total: 0, b_total: 1, both: 0, a_only: 0, b_only: 1 },
        meta: { ...report.meta, total_items: 0, total_pages: 0 },
      });
    });
    await chooseBoth();
    expect(await screen.findByText(/No attendee check-ins recorded/)).toBeInTheDocument();
    expect(screen.getByText('No attendees in this group.')).toBeInTheDocument();
    const basis = screen.getByRole('combobox', { name: 'Compare by' });
    fireEvent.change(basis, { target: { value: 'registered' } });
    await waitFor(() => expect(requests).toHaveLength(2));
    fireEvent.change(basis, { target: { value: 'checked_in' } });
    await screen.findByText('No attendees in this group.');
    await act(async () => resolve(json(report)));
    expect(screen.queryByText('Lê An')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await screen.findByText('Could not compare events');
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await screen.findByText('No attendees in this group.');
  });
});
