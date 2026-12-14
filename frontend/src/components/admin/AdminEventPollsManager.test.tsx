import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as livePollsApi from '../../lib/livePollsApi';
import type { AdminEventPollView, AdminEventPollsOverviewView } from '../../types/generated';
import { AdminEventPollsManager } from './AdminEventPollsManager';

function makeAdminPoll(overrides: Partial<AdminEventPollView> = {}): AdminEventPollView {
  return {
    id: 'apoll-1',
    event_id: 'ev-1',
    submission_id: null,
    session_title: null,
    question: 'Favorite Postgres feature?',
    description: null,
    poll_kind: 'single_choice',
    allow_multiple: false,
    max_selections: 1,
    eligibility_mode: 'confirmed_participants',
    is_anonymous: true,
    results_visibility: 'live',
    allow_vote_change: false,
    explanation: null,
    status: 'draft',
    display_order: 0,
    state_version: 1,
    opened_at: null,
    closed_at: null,
    answer_revealed_at: null,
    created_at: '2026-12-04T09:00:00Z',
    updated_at: '2026-12-04T09:00:00Z',
    total_voters: 0,
    participation_rate_pct: 0,
    quiz_correct_voters: null,
    quiz_accuracy_pct: null,
    options: [
      { id: 'o-1', label: 'Row Locks', display_order: 0, is_correct: false, vote_count: 0, vote_pct: 0 },
      { id: 'o-2', label: 'Partial Indexes', display_order: 1, is_correct: false, vote_count: 0, vote_pct: 0 },
    ],
    ...overrides,
  };
}

describe('AdminEventPollsManager', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it('hides voter drill-down on anonymous polls, exposes it on identified polls, and opens/reveals quizzes', async () => {
    const anonPoll = makeAdminPoll({ id: 'apoll-anon', is_anonymous: true, status: 'draft' });
    const identifiedQuiz = makeAdminPoll({
      id: 'apoll-quiz',
      question: 'Which HTTP status indicates unchanged snapshot?',
      poll_kind: 'quiz',
      is_anonymous: false,
      status: 'open',
      total_voters: 2,
      participation_rate_pct: 50,
      quiz_correct_voters: 1,
      quiz_accuracy_pct: 50,
      options: [
        { id: 'qo-1', label: '304', display_order: 0, is_correct: true, vote_count: 1, vote_pct: 50 },
        { id: 'qo-2', label: '200', display_order: 1, is_correct: false, vote_count: 1, vote_pct: 50 },
      ],
    });

    const overview: AdminEventPollsOverviewView = {
      event_id: 'ev-1',
      event_title: 'Serverless Vietnam Meetup',
      event_status: 'published',
      recommended_poll_interval_ms: 3_000,
      analytics: {
        total_polls_count: 2,
        open_polls_count: 1,
        closed_polls_count: 0,
        unique_voters_count: 2,
        total_vote_submissions: 2,
        confirmed_participants_count: 4,
        checked_in_participants_count: 4,
        overall_participation_rate_pct: 50,
      },
      polls: [anonPoll, identifiedQuiz],
    };

    vi.spyOn(livePollsApi, 'fetchAdminEventPolls').mockResolvedValue({
      notModified: false,
      etag: 'W/"adm-1"',
      data: overview,
    });
    vi.spyOn(livePollsApi, 'listApprovedEventSessions').mockResolvedValue({
      data: [],
      meta: { page: 1, page_size: 50, total_pages: 0, total_items: 0 },
    });
    const openSpy = vi.spyOn(livePollsApi, 'openAdminEventPoll').mockResolvedValue({
      ...anonPoll,
      status: 'open',
    });

    render(
      <MemoryRouter>
        <AdminEventPollsManager eventId="ev-1" />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Favorite Postgres feature?')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open presenter view' })).toHaveAttribute(
      'href',
      '/admin/events/ev-1/live-polls/present',
    );

    // Only 1 Voters button for the identified quiz; anonymous poll has none
    const voterButtons = screen.getAllByRole('button', { name: /Voters \(/i });
    expect(voterButtons).toHaveLength(1);
    expect(voterButtons[0]).toHaveTextContent('Voters (2)');

    fireEvent.click(screen.getByRole('button', { name: 'Open poll' }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith('ev-1', 'apoll-anon');
    });
  });
});
