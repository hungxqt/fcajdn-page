import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router-dom';
import userEvent from '@testing-library/user-event';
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
  speaker_interest_count: 0,
  viewer_has_voted: false,
  viewer_has_speaker_interest: false,
  viewer_speaker_interest_note: null,
  can_withdraw: false,
  is_author: false,
  author: { id: 'u-1', name: 'Khoa' },
  target_event: { id: 'ev-next', title: 'Databases Conf' },
  moderation_note: null,
  merged_into_topic: null,
  merged_at: null,
  withdrawn_at: null,
  created_at: '2026-11-18T00:00:00Z',
  updated_at: '2026-11-18T00:00:00Z',
};

function response(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function renderTopicBank(role = 'admin', initialEntry = '/admin/topic-bank') {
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
    <MemoryRouter initialEntries={[initialEntry]}>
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

  it('applies Enter from page two, retries the same empty search, and clears the applied count', async () => {
    const user = userEvent.setup();
    const { list } = renderTopicBank('admin', '/admin/topic-bank?page=2&status=open');
    await screen.findByRole('group', { name: 'Top pagination, page 2 of 2' });
    expect(screen.getByText('1 filter applied')).toBeInTheDocument();
    list.mockReturnValueOnce(response({ description: 'Catalog unavailable' }, 400));
    list.mockReturnValueOnce(response({ data: [], meta: { page: 1, page_size: 25, total_items: 0, total_pages: 0 } }));
    await user.type(screen.getByLabelText('Search topic titles'), 'missing{Enter}');
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No matching topic requests')).toBeInTheDocument();
    expect(list.mock.lastCall?.[0].toString()).toContain('q=missing');
    expect(list.mock.lastCall?.[0].get('page')).toBe('1');
    expect(screen.getByText('2 filters applied')).toBeInTheDocument();
    await user.click(within(screen.getByLabelText('Search topic titles').closest('form')!).getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByText('0 filters applied')).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: topic.title })).toBeVisible();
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

  it('supports moderation details, interested speakers inspection, and duplicate merging', async () => {
    setCsrfToken('csrf-test');
    const secondTopic: TopicRequestView = {
      ...topic,
      id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
      title: 'Canonical Databases Topic',
      vote_count: 25,
      speaker_interest_count: 1,
    };
    const rows: TopicRequestView[] = [{ ...topic, speaker_interest_count: 1 }, secondTopic];
    const patchCalls: Array<Record<string, unknown>> = [];
    const mergeCalls: Array<{ sourceId: string; body: Record<string, unknown> }> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'http://localhost');
      const method = init?.method ?? 'GET';
      if (url.pathname === '/api/v1/me') {
        return response({ id: 'admin', name: 'Admin', role: 'admin', status: 'active', email_verified: true });
      }
      if (url.pathname === '/api/v1/admin/topic-bank') {
        return response({
          data: rows,
          meta: { page: 1, page_size: 25, total_items: rows.length, total_pages: 1 },
        });
      }
      if (url.pathname === '/api/v1/admin/events') {
        return response({
          data: [
            {
              id: 'ev-draft-1',
              title: 'Draft Cloud Day',
              status: 'draft',
              starts_at: '2026-12-20T02:00:00Z',
              ends_at: '2026-12-20T05:00:00Z',
              timezone: 'Asia/Ho_Chi_Minh',
              location_type: 'in_person',
              capacity: 50,
              registered_count: 0,
              approved_speaker_count: 0,
              max_speakers: 5,
              pending_applications_count: 0,
              stale_pending_count: 0,
              venue_capacity_limit: 50,
              is_archived: false,
            },
          ],
          meta: { page: 1, page_size: 50, total_items: 1, total_pages: 1 },
        });
      }
      if (url.pathname === `/api/v1/admin/topic-bank/${topic.id}/speaker-interests`) {
        return response({
          items: [
            {
              user_id: 'u-spk',
              name: 'Minh Speaker',
              note: 'Can run a live Patroni demo.',
              created_at: '2026-12-01T00:00:00Z',
              updated_at: '2026-12-01T00:00:00Z',
            },
          ],
        });
      }
      if (url.pathname === `/api/v1/admin/topic-bank/${topic.id}` && method === 'PATCH') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        patchCalls.push(body);
        return response({ ...rows[0], ...body });
      }
      if (url.pathname === `/api/v1/admin/topic-bank/${topic.id}/merge` && method === 'POST') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        mergeCalls.push({ sourceId: topic.id, body });
        return response({
          source: {
            ...rows[0],
            status: 'archived',
            vote_count: 0,
            speaker_interest_count: 0,
            merged_into_topic: { id: secondTopic.id, title: secondTopic.title },
          },
          target: { ...secondTopic, vote_count: 35, speaker_interest_count: 2 },
          merged_votes: 10,
          merged_speaker_interests: 1,
          repointed_submissions: 0,
        });
      }
      return response({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/topic-bank']}>
        <App />
      </MemoryRouter>,
    );

    const firstTitleLink = await screen.findByRole('link', { name: topic.title });
    const firstRow = within(firstTitleLink.closest('tr')!);

    // 1. Inspect interested speakers (zero email PII).
    fireEvent.click(firstRow.getByRole('button', { name: /Speakers \(1\)/ }));
    expect(await screen.findByText('Minh Speaker')).toBeInTheDocument();
    expect(screen.getByText('Can run a live Patroni demo.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));

    // 2. Edit moderation note & target draft event.
    fireEvent.click(firstRow.getByRole('button', { name: 'Details' }));
    await screen.findByRole('option', { name: /Draft Cloud Day \(draft\)/ });
    fireEvent.change(screen.getByLabelText(/Target event/), { target: { value: 'ev-draft-1' } });
    fireEvent.change(screen.getByLabelText(/Moderation note/), {
      target: { value: 'Targeted for Q1 meetup' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save moderation' }));
    await waitFor(() =>
      expect(patchCalls).toContainEqual({
        status: 'open',
        target_event_id: 'ev-draft-1',
        moderation_note: 'Targeted for Q1 meetup',
      }),
    );

    // 3. Merge duplicate into canonical topic.
    fireEvent.click(firstRow.getByRole('button', { name: 'Merge' }));
    fireEvent.change(screen.getByLabelText(/Canonical target topic/), {
      target: { value: secondTopic.id },
    });
    fireEvent.change(screen.getByLabelText(/Moderation note/), {
      target: { value: 'Merged duplicate' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Merge duplicate' }));
    await waitFor(() =>
      expect(mergeCalls).toContainEqual({
        sourceId: topic.id,
        body: { target_topic_id: secondTopic.id, moderation_note: 'Merged duplicate' },
      }),
    );
    expect(await screen.findByText(/Merged "PostgreSQL failover" into "Canonical Databases Topic"/)).toBeInTheDocument();
  });
});
