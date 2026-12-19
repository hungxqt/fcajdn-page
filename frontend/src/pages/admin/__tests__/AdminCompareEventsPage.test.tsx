import { Suspense } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { matchRoutes, MemoryRouter, useLocation } from 'react-router-dom';
import { pageRoutes } from '../../../routes';
import type { EventOverlapResponse } from '../../../types/generated/EventOverlapResponse';

const auth = vi.hoisted(() => ({ isAdmin: true, user: { id: 'me', mfa_enabled: true } }));
vi.mock('../../../context/AuthContext', () => ({ useAuth: () => auth }));

const path = '/admin/analytics/compare';
const a = {
  id: 'aaaaaaaa-0000-4000-8000-000000000000', title: 'Cloud Lab', status: 'completed', starts_at: '2025-07-01T01:00:00Z',
  ends_at: '2025-07-01T02:00:00Z', has_check_ins: true,
} as const;
const b = {
  id: 'bbbbbbbb-0000-4000-8000-000000000000', title: 'Data Day', status: 'published', starts_at: '2025-08-01T01:00:00Z',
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

function comparisonUrl(params: Record<string, string> = {}) {
  return path + '?' + new URLSearchParams({ event_a: a.id, event_b: b.id, ...params });
}

function CurrentSearch() {
  return <output data-testid="search-params">{useLocation().search}</output>;
}

function setup(compare: (params: URLSearchParams) => Response | Promise<Response> = () => json(report), entry = path) {
  const requests: URLSearchParams[] = [];
  const fetch = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'http://localhost');
    const params = url.searchParams;
    if (url.pathname === '/api/v1/admin/attendee-overlap') {
      requests.push(params);
      return compare(params);
    }
    if (url.pathname === '/api/v1/admin/events/' + b.id) return json(b);
    if (url.pathname === '/api/v1/admin/events') {
      const completed = params.get('status') === 'completed';
      const page = Number(params.get('page'));
      const older = { ...a, id: 'cccccccc-0000-4000-8000-000000000000', title: 'Older event' };
      const other = {
        ...b,
        location: { type: 'in_person', venue_name: 'AWS Center Đà Nẵng' },
      };
      return json({
        data: completed ? [page === 1 ? a : older] : [other],
        meta: { page, page_size: 4, total_items: completed ? 5 : 1, total_pages: completed ? 2 : 1 },
      });
    }
    throw new Error('Unexpected request ' + url.pathname);
  });
  const route = matchRoutes(pageRoutes, path)?.at(-1)?.route;
  render(
    <MemoryRouter initialEntries={[entry]}>
      <CurrentSearch />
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
    expect(await screen.findByRole('button', { name: /Data Day.*AWS Center Đà Nẵng/ })).toBeVisible();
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
    const basis = screen.getByRole('combobox', { name: 'Compare by' });
    expect(basis).toHaveValue('registered');
    expect(within(basis).getAllByRole('option').map((option) => option.textContent))
      .toEqual(['Registered', 'Checked in']);
    expect(screen.getByText('26 registered')).toBeVisible();
    expect(screen.getByText('24 registered')).toBeVisible();
    expect(screen.getByText('See who registered for both events or just one.')).toBeVisible();
    expect(Object.fromEntries(requests[0])).toEqual({
      event_a: a.id, event_b: b.id, basis: 'registered', segment: 'both', page: '1', page_size: '20',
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
    await user.selectOptions(basis, 'checked_in');
    await screen.findByText('Lê An');
    expect(requests.at(-1)?.get('basis')).toBe('checked_in');
    expect(new URLSearchParams(screen.getByTestId('search-params').textContent ?? '').get('basis'))
      .toBe('checked_in');
    expect(screen.getByText('26 checked in')).toBeVisible();
    expect(screen.getByText('24 checked in')).toBeVisible();
    expect(screen.getByText(/See who checked in at both events/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Swap events' }));
    await waitFor(() => expect(Object.fromEntries(requests.at(-1)!)).toMatchObject({
      event_a: b.id, event_b: a.id, page: '1', segment: 'b_only', basis: 'checked_in',
    }));
  });

  it('restores the selected events, basis, tab and page from the URL', async () => {
    const { requests } = setup(() => json({
      ...report, meta: { ...report.meta, page: 2 },
    }), comparisonUrl({ basis: 'checked_in', segment: 'a_only', page: '2' }));

    expect(await screen.findByText('Lê An')).toBeVisible();
    expect(screen.getByText(a.title)).toBeVisible();
    expect(screen.getByText(b.title)).toBeVisible();
    expect(screen.getByRole('combobox', { name: 'Compare by' })).toHaveValue('checked_in');
    expect(screen.getByRole('tab', { name: 'Only A 5' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('group', { name: 'Top pagination, page 2 of 2' })).toBeVisible();
    expect(requests).toHaveLength(1);
    expect(Object.fromEntries(requests[0])).toEqual({
      event_a: a.id, event_b: b.id, basis: 'checked_in', segment: 'a_only', page: '2', page_size: '20',
    });
  });

  it('keeps a valid selection when the other event ID is malformed', async () => {
    const { requests } = setup(undefined, comparisonUrl({ event_a: 'bad-id', basis: 'registered' }));

    expect(await screen.findByText(b.title)).toBeVisible();
    expect(screen.getByRole('button', { name: 'Choose event A' })).toBeVisible();
    expect(screen.getByRole('button', { name: 'Change event B' })).toBeVisible();
    expect(screen.getByRole('combobox', { name: 'Compare by' })).toHaveValue('registered');
    expect(requests).toHaveLength(0);
  });

  it.each(['0', '-1', '1.5', '2more', '1000001', '9007199254740992'])(
    'uses the defaults for invalid basis, segment and page %s',
    async (page) => {
      const { requests } = setup(undefined, comparisonUrl({ basis: 'guest', segment: 'constructor', page }));

      expect(await screen.findByText('Lê An')).toBeVisible();
      expect(screen.getByRole('combobox', { name: 'Compare by' })).toHaveValue('registered');
      expect(Object.fromEntries(requests[0])).toMatchObject({ basis: 'registered', segment: 'both', page: '1' });
    },
  );

  it.each(['A', 'B'] as const)('clears Event %s and returns focus to its Choose button', async (slot) => {
    const user = userEvent.setup();
    const { requests } = setup(undefined, comparisonUrl({ basis: 'registered', page: '2' }));
    await screen.findByText('Lê An');
    await user.click(screen.getByRole('button', { name: 'Clear event ' + slot }));

    const other = slot === 'A' ? 'B' : 'A';
    expect(screen.getByRole('button', { name: 'Choose event ' + slot })).toHaveFocus();
    expect(screen.getByRole('button', { name: 'Change event ' + other })).toBeVisible();
    expect(screen.getByText(slot === 'A' ? b.title : a.title)).toBeVisible();
    expect(screen.getByRole('combobox', { name: 'Compare by' })).toHaveValue('registered');
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Lê An' })).not.toBeInTheDocument();
    expect(Object.fromEntries(new URLSearchParams(screen.getByTestId('search-params').textContent ?? ''))).toEqual({
      ['event_' + other.toLowerCase()]: slot === 'A' ? b.id : a.id,
      basis: 'registered', segment: 'both', page: '1',
    });
    expect(requests).toHaveLength(1);
  });

  it('shows the start date in Vietnam time and offers Registered for an upcoming event', async () => {
    const user = userEvent.setup();
    const upcoming = { ...b, starts_at: '2099-07-31T20:00:00Z', has_check_ins: false };
    const { requests } = setup(() => json({
      ...report, events: { a, b: upcoming }, summary: { ...report.summary, b_total: 0 },
    }), comparisonUrl({ basis: 'checked_in' }));

    expect(await screen.findByText(/No check-ins yet\. This event starts on 08\/01\/2099\./)).toBeVisible();
    expect(screen.getByText('0 checked in')).toBeVisible();
    const switchButton = screen.getByRole('button', { name: 'Switch to Registered' });
    screen.getByRole('button', { name: 'Refresh' }).focus();
    await user.tab();
    expect(switchButton).toHaveFocus();
    await user.keyboard('{Enter}');

    expect(await screen.findByText('0 registered')).toBeVisible();
    expect(screen.queryByText(/No check-ins yet/)).not.toBeInTheDocument();
    const basis = screen.getByRole('combobox', { name: 'Compare by' });
    expect(basis).toHaveValue('registered');
    expect(basis).toHaveFocus();
    expect(requests.at(-1)?.get('basis')).toBe('registered');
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
    }, comparisonUrl({ basis: 'checked_in' }));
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
