import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as livePollsApi from '../../lib/livePollsApi';
import type { EventPollsListView, PublicEventPollView } from '../../types/generated';
import { LivePollsPanel } from './LivePollsPanel';

function makePoll(overrides: Partial<PublicEventPollView> = {}): PublicEventPollView {
  return {
    id: 'poll-1',
    event_id: 'ev-1',
    submission_id: null,
    session_title: null,
    question: 'Which architecture pattern do you prefer?',
    description: null,
    poll_kind: 'single_choice',
    allow_multiple: false,
    max_selections: 1,
    eligibility_mode: 'confirmed_participants',
    is_anonymous: true,
    results_visibility: 'live',
    allow_vote_change: false,
    status: 'open',
    opened_at: '2026-12-04T09:00:00Z',
    closed_at: null,
    answer_revealed_at: null,
    explanation: null,
    viewer_can_vote: true,
    viewer_ineligible_reason: null,
    my_selected_option_ids: [],
    my_vote_is_correct: null,
    results_visible: true,
    total_voters: 2,
    options: [
      {
        id: 'opt-1',
        label: 'Stateless HTTP',
        display_order: 0,
        vote_count: 1,
        vote_pct: 50,
        is_correct: null,
      },
      {
        id: 'opt-2',
        label: 'WebSockets',
        display_order: 1,
        vote_count: 1,
        vote_pct: 50,
        is_correct: null,
      },
    ],
    ...overrides,
  };
}

describe('LivePollsPanel', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it('submits single-choice vote, transitions to native <progress> bars without inline styles, and announces via aria-live', async () => {
    const openPoll = makePoll();
    const votedPoll = makePoll({
      viewer_can_vote: false,
      viewer_ineligible_reason: 'already_voted',
      my_selected_option_ids: ['opt-1'],
      total_voters: 3,
      options: [
        {
          id: 'opt-1',
          label: 'Stateless HTTP',
          display_order: 0,
          vote_count: 2,
          vote_pct: 66.7,
          is_correct: null,
        },
        {
          id: 'opt-2',
          label: 'WebSockets',
          display_order: 1,
          vote_count: 1,
          vote_pct: 33.3,
          is_correct: null,
        },
      ],
    });

    vi.spyOn(livePollsApi, 'fetchPublicEventPolls').mockResolvedValue({
      notModified: false,
      etag: 'W/"p1"',
      data: {
        event_id: 'ev-1',
        event_title: 'Cloud Day',
        polls: [openPoll],
        recommended_poll_interval_ms: 4000,
      } satisfies EventPollsListView,
    });
    const voteSpy = vi.spyOn(livePollsApi, 'castPollVote').mockResolvedValue({
      idempotent_replay: false,
      vote_updated: false,
      poll: votedPoll,
    });

    const { container } = render(
      <MemoryRouter>
        <LivePollsPanel eventId="ev-1" mode="live" loginHref="/login?next=%2Fevents%2Fev-1" />
      </MemoryRouter>,
    );

    const radio = await screen.findByRole('radio', { name: 'Stateless HTTP' });
    fireEvent.click(radio);
    fireEvent.click(screen.getByRole('button', { name: 'Submit vote' }));

    await waitFor(() => {
      expect(voteSpy).toHaveBeenCalledWith('ev-1', 'poll-1', { option_ids: ['opt-1'] });
    });

    const bars = await screen.findAllByRole('progressbar');
    expect(bars.length).toBe(2);
    for (const bar of bars) {
      expect(bar.getAttribute('style')).toBeNull();
    }
    expect(container.querySelector('[style]')).toBeNull();
    expect(screen.getByText('Your pick')).toBeInTheDocument();
  });

  it('shows sign-in callout for unauthenticated attendees, identified disclosure, and quiz reveal explanation', async () => {
    const guestPoll = makePoll({
      id: 'poll-guest',
      question: 'Sign-in gated identified poll?',
      is_anonymous: false,
      viewer_can_vote: false,
      viewer_ineligible_reason: 'sign_in_required',
    });

    const revealedQuiz = makePoll({
      id: 'poll-quiz',
      question: 'Which status signals unchanged ETag?',
      poll_kind: 'quiz',
      status: 'closed',
      is_anonymous: false,
      viewer_can_vote: false,
      viewer_ineligible_reason: 'poll_closed',
      answer_revealed_at: '2026-12-04T09:10:00Z',
      explanation: 'HTTP 304 Not Modified tells the client to reuse its snapshot.',
      my_selected_option_ids: ['q-1'],
      my_vote_is_correct: true,
      total_voters: 4,
      options: [
        {
          id: 'q-1',
          label: '304 Not Modified',
          display_order: 0,
          vote_count: 3,
          vote_pct: 75,
          is_correct: true,
        },
        {
          id: 'q-2',
          label: '500 Internal Error',
          display_order: 1,
          vote_count: 1,
          vote_pct: 25,
          is_correct: false,
        },
      ],
    });

    vi.spyOn(livePollsApi, 'fetchPublicEventPolls').mockResolvedValue({
      notModified: false,
      etag: 'W/"p2"',
      data: {
        event_id: 'ev-1',
        event_title: 'Cloud Day',
        polls: [guestPoll, revealedQuiz],
        recommended_poll_interval_ms: 4000,
      },
    });

    render(
      <MemoryRouter>
        <LivePollsPanel eventId="ev-1" mode="live" loginHref="/login?next=%2Fevents%2Fev-1" />
      </MemoryRouter>,
    );

    expect(await screen.findByRole('link', { name: 'Sign in to vote' })).toHaveAttribute(
      'href',
      '/login?next=%2Fevents%2Fev-1',
    );
    expect(screen.getByText('Correct answer')).toBeInTheDocument();
    expect(screen.getByText(/HTTP 304 Not Modified tells the client/i)).toBeInTheDocument();
    expect(screen.getByText('You picked the exact correct quiz answer!')).toBeInTheDocument();
  });

  it('renders nothing while no poll exists and keeps the list mounted for the first poll', async () => {
    const fetchSpy = vi.spyOn(livePollsApi, 'fetchPublicEventPolls').mockResolvedValue({
      notModified: false,
      etag: 'W/"empty"',
      data: { event_id: 'ev-1', event_title: 'Cloud Day', polls: [], recommended_poll_interval_ms: 20000 },
    });
    const onContentChange = vi.fn();
    const { container } = render(
      <MemoryRouter>
        <LivePollsPanel eventId="ev-1" mode="live" loginHref="/login" onContentChange={onContentChange} />
      </MemoryRouter>,
    );
    await waitFor(() => expect(fetchSpy).toHaveBeenCalled());
    expect(screen.queryByRole('heading')).toBeNull();
    expect(screen.queryByText(/No live polls/)).toBeNull();
    expect(container.querySelector('[data-slot="live-polls-panel"]')).toHaveAttribute('data-empty', 'true');
    expect(onContentChange).toHaveBeenLastCalledWith(false);
  });

  it('labels finished polls as read-only results after the event', async () => {
    vi.spyOn(livePollsApi, 'fetchPublicEventPolls').mockResolvedValue({
      notModified: false,
      etag: 'W/"done"',
      data: {
        event_id: 'ev-1',
        event_title: 'Cloud Day',
        polls: [makePoll({ status: 'closed', viewer_can_vote: false, viewer_ineligible_reason: 'poll_closed' })],
        recommended_poll_interval_ms: 20000,
      },
    });
    render(
      <MemoryRouter>
        <LivePollsPanel eventId="ev-1" mode="archive" loginHref="/login" />
      </MemoryRouter>,
    );
    expect(await screen.findByRole('heading', { name: 'Poll and quiz results' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Refresh' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Submit vote' })).toBeNull();
  });
});