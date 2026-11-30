import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router-dom';
import App from '../../App';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { TopicRequestView } from '../../types/api';

const topic: TopicRequestView = {
  id: 'f6c40b1b-62b0-4946-b648-e48a527483ae',
  title: 'PostgreSQL failover',
  description: null,
  tags: [],
  status: 'open',
  vote_count: 14,
  viewer_has_voted: false,
  is_author: false,
  author: { id: 'u-1', name: 'Khoa' },
  target_event: { id: 'ev-next', title: 'Databases Conf' },
  created_at: '2026-11-18T00:00:00Z',
  updated_at: '2026-11-18T00:00:00Z',
};

function response(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function renderTopicBank(role = 'admin') {
  let row = topic;
  const list = vi.fn((params: URLSearchParams) => {
    const page = Number(params.get('page') ?? '1');
    return response({
      data: [row],
      meta: { page, page_size: 25, total_items: 26, total_pages: 2 },
    });
  });
  const patch = vi.fn((body: string) => {
    row = { ...row, ...JSON.parse(body) };
    return response(row);
  });
  setCsrfToken('csrf-test');
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = new URL(String(input), 'http://localhost');
    if (url.pathname === '/api/v1/me') {
      return response({ id: 'admin', name: 'Admin', role, status: 'active', email_verified: true });
    }
    if (url.pathname === '/api/v1/admin/topic-bank') return list(url.searchParams);
    if (url.pathname === '/api/v1/admin/topic-bank/' + topic.id && init?.method === 'PATCH') {
      return patch(String(init.body));
    }
    return response({}, 404);
  });
  render(
    <MemoryRouter initialEntries={['/admin/topic-bank']}>
      <App />
    </MemoryRouter>,
  );
  return { list, patch };
}

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('Admin Topic bank', () => {
  it('shows topic context and resets pagination when filters change', async () => {
    const { list } = renderTopicBank();
    const context = await screen.findByRole('link', { name: topic.title });
    expect(context).toHaveAttribute('href', '/topic-bank?topic_id=' + topic.id);
    const row = within(context.closest('tr')!);
    expect(row.getByRole('link', { name: 'Khoa' })).toHaveAttribute('href', '/admin/users/u-1');
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(context) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(context) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(row.getByText('14')).toBeInTheDocument();
    expect(row.getByText('Open voting', { selector: 'span' })).toBeInTheDocument();
    expect(row.getByText('Databases Conf')).toBeInTheDocument();

    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('group', { name: 'Top pagination, page 2 of 2' })).toHaveFocus();
    await waitFor(() => expect(list.mock.lastCall?.[0].get('page')).toBe('2'));

    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'archived' } });
    await waitFor(() => {
      expect(list.mock.lastCall?.[0].get('status')).toBe('archived');
      expect(list.mock.lastCall?.[0].get('page')).toBe('1');
    });
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'recent' } });
    await waitFor(() => expect(list.mock.lastCall?.[0].get('sort')).toBe('recent'));
    fireEvent.change(screen.getByLabelText('Search topic titles'), { target: { value: 'PostgreSQL' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    await waitFor(() => expect(list.mock.lastCall?.[0].get('q')).toBe('PostgreSQL'));
  });

  it('requires confirmation, shows the backend error, and refreshes after retry', async () => {
    const { list, patch } = renderTopicBank();
    patch.mockImplementationOnce(() =>
      response({ code: 'conflict', description: 'This topic was changed by another admin.' }, 409),
    );
    const select = await screen.findByLabelText('Change status for ' + topic.title);
    fireEvent.change(select, { target: { value: 'scheduled' } });
    await screen.findByRole('button', { name: 'Change status' });
    expect(patch).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(patch).not.toHaveBeenCalled();
    expect(select).toHaveValue('open');

    fireEvent.change(select, { target: { value: 'scheduled' } });
    fireEvent.click(await screen.findByRole('button', { name: 'Change status' }));
    expect(await screen.findByText('This topic was changed by another admin.')).toBeInTheDocument();
    expect(select).toHaveValue('open');
    fireEvent.click(await screen.findByRole('button', { name: 'Change status' }));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(JSON.stringify({ status: 'scheduled' })));
    await waitFor(() => expect(screen.getByLabelText('Change status for ' + topic.title)).toHaveValue('scheduled'));
    expect(list).toHaveBeenCalledTimes(2);
  });

  it('keeps regular users from requesting the admin list', async () => {
    const { list } = renderTopicBank('user');
    await screen.findByText('Access denied');
    expect(list).not.toHaveBeenCalled();
  });
});
