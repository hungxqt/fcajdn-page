import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { TopicRequestView } from '../../types/api';
import { TopicBankPage } from './TopicBankPage';

function jsonResp(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeTopic(overrides: Partial<TopicRequestView> = {}): TopicRequestView {
  return {
    id: '11111111-1111-4111-8111-111111111111',
    title: 'Zero-Downtime Postgres Upgrades',
    description: 'Logical replication strategies on RDS.',
    tags: ['postgres', 'aws-rds'],
    status: 'open',
    vote_count: 8,
    speaker_interest_count: 1,
    viewer_has_voted: true,
    viewer_has_speaker_interest: false,
    viewer_speaker_interest_note: null,
    can_withdraw: true,
    is_author: true,
    author: { id: 'u-author', name: 'Linh' },
    target_event: null,
    moderation_note: 'Looking for production case studies.',
    merged_into_topic: null,
    merged_at: null,
    withdrawn_at: null,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('TopicBankPage P4-F03 workflows', () => {
  it('renders detail route /topic-bank/:topicId with merged banner and moderation note', async () => {
    const mergedTopic = makeTopic({
      status: 'archived',
      can_withdraw: false,
      merged_into_topic: {
        id: '22222222-2222-4222-8222-222222222222',
        title: 'PostgreSQL High Availability Patterns',
      },
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/me') {
        return jsonResp({ id: 'u-1', name: 'Viewer', role: 'user', status: 'active', email_verified: true });
      }
      if (url === '/api/v1/me/ui-hints') return jsonResp({ dismissed_keys: [] });
      if (url === '/api/v1/tags/suggestions') return jsonResp({ tags: [] });
      if (url === `/api/v1/topic-bank/${mergedTopic.id}`) return jsonResp(mergedTopic);
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={[`/topic-bank/${mergedTopic.id}`]}>
        <AuthProvider>
          <Routes>
            <Route path="/topic-bank/:topicId" element={<TopicBankPage />} />
            <Route path="/topic-bank" element={<TopicBankPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Zero-Downtime Postgres Upgrades')).toBeInTheDocument();
    expect(screen.getByText(/Organizer note:/)).toBeInTheDocument();
    const canonicalLink = screen.getByRole('link', {
      name: 'PostgreSQL High Availability Patterns',
    });
    expect(canonicalLink).toHaveAttribute(
      'href',
      '/topic-bank/22222222-2222-4222-8222-222222222222',
    );
  });

  it('shows debounced similar topic hints, speaker interest dialog, and author withdrawal', async () => {
    setCsrfToken('csrf-test');
    let currentTopic = makeTopic();
    const interestPost = vi.fn();
    const interestDelete = vi.fn();
    const withdrawPost = vi.fn();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') {
        return jsonResp({ id: 'u-author', name: 'Linh', role: 'user', status: 'active', email_verified: true });
      }
      if (url === '/api/v1/me/ui-hints') return jsonResp({ dismissed_keys: [] });
      if (url === '/api/v1/tags/suggestions') {
        return jsonResp({
          tags: [{ slug: 'aws-serverless', label: 'AWS Serverless', category: 'Compute' }],
        });
      }
      if (url.startsWith('/api/v1/topic-bank/similar?')) {
        return jsonResp({
          items: [
            {
              id: '33333333-3333-4333-8333-333333333333',
              title: 'Zero-Downtime Blue/Green DB Cutovers',
              status: 'open',
              vote_count: 11,
              speaker_interest_count: 2,
            },
          ],
        });
      }
      if (url === `/api/v1/topic-bank/${currentTopic.id}/speaker-interest` && method === 'POST') {
        const parsed = JSON.parse(String(init?.body ?? '{}')) as { note?: string | null };
        interestPost(parsed);
        currentTopic = {
          ...currentTopic,
          speaker_interest_count: 2,
          viewer_has_speaker_interest: true,
          viewer_speaker_interest_note: parsed.note ?? null,
        };
        return jsonResp({
          id: currentTopic.id,
          speaker_interest_count: 2,
          viewer_has_speaker_interest: true,
          note: parsed.note ?? null,
        });
      }
      if (url === `/api/v1/topic-bank/${currentTopic.id}/speaker-interest` && method === 'DELETE') {
        interestDelete();
        currentTopic = {
          ...currentTopic,
          speaker_interest_count: 1,
          viewer_has_speaker_interest: false,
          viewer_speaker_interest_note: null,
        };
        return jsonResp({
          id: currentTopic.id,
          speaker_interest_count: 1,
          viewer_has_speaker_interest: false,
          note: null,
        });
      }
      if (url === `/api/v1/topic-bank/${currentTopic.id}/withdraw` && method === 'POST') {
        withdrawPost();
        currentTopic = { ...currentTopic, status: 'withdrawn', can_withdraw: false };
        return jsonResp(currentTopic);
      }
      if (url.startsWith('/api/v1/topic-bank')) {
        return jsonResp({
          data: [currentTopic],
          meta: { page: 1, page_size: 50, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResp({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/topic-bank']}>
        <AuthProvider>
          <Routes>
            <Route path="/topic-bank" element={<TopicBankPage />} />
            <Route path="/topic-bank/:topicId" element={<TopicBankPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Zero-Downtime Postgres Upgrades')).toBeInTheDocument();

    // Debounced similar-topic check in Suggest form
    fireEvent.click(screen.getByRole('button', { name: 'Suggest a topic' }));
    fireEvent.change(screen.getByLabelText(/Topic title/), {
      target: { value: 'Zero-Downtime' },
    });
    expect(
      await screen.findByText('Zero-Downtime Blue/Green DB Cutovers', {}, { timeout: 2000 }),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '+ AWS Serverless' })).toBeInTheDocument();

    // Speaker interest upsert + remove via native modal
    fireEvent.click(screen.getByRole('button', { name: 'I can speak on this' }));
    fireEvent.change(screen.getByLabelText(/Optional pitch note/), {
      target: { value: 'Can demo pglogical failover' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save speaker interest' }));
    await waitFor(() =>
      expect(interestPost).toHaveBeenCalledWith({ note: 'Can demo pglogical failover' }),
    );
    expect(await screen.findByRole('button', { name: 'Speaking interest saved' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Speaking interest saved' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Remove interest' }));
    await waitFor(() => expect(interestDelete).toHaveBeenCalledTimes(1));

    // Author withdrawal confirmation
    fireEvent.click(screen.getByRole('button', { name: 'Withdraw' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Withdraw topic' }));
    await waitFor(() => expect(withdrawPost).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(screen.queryByText('Zero-Downtime Postgres Upgrades')).not.toBeInTheDocument(),
    );
  });
});
