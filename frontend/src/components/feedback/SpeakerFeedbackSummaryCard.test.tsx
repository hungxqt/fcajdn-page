import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { SpeakerFeedbackSummaryCard } from './SpeakerFeedbackSummaryCard';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { AuthProvider } from '../../context/AuthContext';
import type { SpeakerOwnFeedbackSummaryView } from '../../types/api';

function buildSummary(
  overrides: Partial<SpeakerOwnFeedbackSummaryView> = {},
): SpeakerOwnFeedbackSummaryView {
  return {
    submission_id: 'sub-digest-1',
    available: true,
    viewer_role: 'co_speaker',
    rating_count: 4,
    average_rating: 4.75,
    distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 3 },
    min_responses_threshold: 3,
    comments_visible: true,
    comments_suppressed_reason: null,
    comments: [{ rating: 5, comment: 'Rất thực tế tại Đà Nẵng!' }],
    talk_context: {
      event_id: 'ev-1',
      event_title: 'AWS Community Day Da Nang',
      event_starts_at: '2026-10-01T01:00:00Z',
      event_ends_at: '2026-10-01T09:00:00Z',
      event_timezone: 'Asia/Ho_Chi_Minh',
      series_title: 'FCAJ Da Nang',
      location_display: 'FPT Complex Đà Nẵng',
      topic_title: 'Serverless Patterns in Production',
      primary_speaker_name: 'Nguyễn Văn An',
      co_speaker_names: ['Trần Thị Bình'],
      session_starts_at: '2026-10-01T02:00:00Z',
      session_ends_at: '2026-10-01T03:00:00Z',
      session_room: 'Hall A',
    },
    session_metrics: {
      rating_count: 4,
      average_rating: 4.75,
      distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 3 },
      qa_questions_count: 5,
      qa_answered_count: 4,
      response_rate_of_event_check_ins_pct: 40.0,
    },
    event_metrics: {
      confirmed_attendee_count: 30,
      checked_in_attendee_count: 10,
      overall_rating_count: 15,
      overall_average_rating: 4.5,
      total_qa_questions_count: 11,
    },
    generated_at: '2026-10-02T00:00:00Z',
    ...overrides,
  };
}

describe('SpeakerFeedbackSummaryCard (P2-F04)', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('separates session metrics vs event context, shows co-speaker badge, and renders print link with zero inline styles', async () => {
    const summary = buildSummary();
    const { container } = render(
      <MemoryRouter>
        <SpeakerFeedbackSummaryCard submissionId="sub-digest-1" initialSummary={summary} />
      </MemoryRouter>,
    );

    expect(screen.getByText('Co-speaker view')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /Your session metrics/i })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /Overall event context/i })).toBeInTheDocument();
    expect(screen.getByText('4.75 / 5')).toBeInTheDocument();
    expect(screen.getByText('40.0%')).toBeInTheDocument();
    expect(screen.getByText('30')).toBeInTheDocument();
    expect(screen.getByText('Rất thực tế tại Đà Nẵng!')).toBeInTheDocument();

    const printLink = screen.getByRole('link', { name: /Print \/ Save PDF/i });
    expect(printLink).toHaveAttribute(
      'href',
      '/me/speaker-submissions/sub-digest-1/feedback-digest/print',
    );
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('triggers Markdown and PDF downloads with credentials include and displays threshold notice when comments are withheld', async () => {
    const summary = buildSummary({
      rating_count: 2,
      comments_visible: false,
      comments_suppressed_reason: 'below_anonymity_threshold',
      comments: [],
      session_metrics: {
        rating_count: 2,
        average_rating: 4.5,
        distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 1 },
        qa_questions_count: 2,
        qa_answered_count: 1,
        response_rate_of_event_check_ins_pct: 20.0,
      },
    });

    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      expect(init?.credentials).toBe('include');
      if (url.endsWith('.md')) {
        return new Response('# Digest', {
          status: 200,
          headers: {
            'Content-Type': 'text/markdown; charset=utf-8',
            'Content-Disposition': 'attachment; filename="feedback-digest-ev-talk.md"',
          },
        });
      }
      if (url.endsWith('.pdf')) {
        return new Response(new Uint8Array([0x25, 0x50, 0x44, 0x46]), {
          status: 200,
          headers: {
            'Content-Type': 'application/pdf',
            'Content-Disposition': 'attachment; filename="feedback-digest-ev-talk.pdf"',
          },
        });
      }
      return new Response('{}', { status: 404 });
    });

    const createUrlSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:digest-url');
    const revokeUrlSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => undefined);

    render(
      <MemoryRouter>
        <SpeakerFeedbackSummaryCard submissionId="sub-digest-1" initialSummary={summary} />
      </MemoryRouter>,
    );

    expect(screen.getByText(/minimum 3 session responses; 2 received so far/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Download Markdown/i }));
    await waitFor(() => expect(clickSpy).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Download PDF/i })).toBeEnabled(),
    );

    fireEvent.click(screen.getByRole('button', { name: /Download PDF/i }));
    await waitFor(() => expect(clickSpy).toHaveBeenCalledTimes(2));
    expect(requestedUrls).toEqual([
      '/api/v1/me/speaker-submissions/sub-digest-1/feedback-digest.md',
      '/api/v1/me/speaker-submissions/sub-digest-1/feedback-digest.pdf',
    ]);
    expect(createUrlSpy).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(revokeUrlSpy).toHaveBeenCalledTimes(2));
  });

  it('allows accepted co-speakers to view anonymous talk feedback fallback on MySubmissionDetailPage without exposing primary-only controls', async () => {
    const coDigest = buildSummary({ viewer_role: 'co_speaker' });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-co-1',
            email: 'co@example.com',
            name: 'Trần Thị Bình',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-digest-1') {
        return new Response(JSON.stringify({ error: 'not_found', description: 'Owner only' }), {
          status: 404,
        });
      }
      if (url === '/api/v1/me/speaker-submissions/sub-digest-1/feedback-summary') {
        return new Response(JSON.stringify(coDigest), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-digest-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /Serverless Patterns in Production/i }),
    ).toBeInTheDocument();
    expect(screen.getByText('Co-speaker')).toBeInTheDocument();
    expect(screen.getByText('Co-speaker view')).toBeInTheDocument();
    expect(screen.getByText('Rất thực tế tại Đà Nẵng!')).toBeInTheDocument();
    expect(screen.queryByText(/Share slides with attendees/i)).not.toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('surfaces friendly rate-limit or unavailable errors on export failure', async () => {
    const summary = buildSummary();
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          error: 'rate_limited',
          description: 'Too many requests',
          errors: { retry_after_seconds: 12 },
        }),
        { status: 429, headers: { 'Retry-After': '12' } },
      ),
    );

    render(
      <MemoryRouter>
        <SpeakerFeedbackSummaryCard submissionId="sub-digest-1" initialSummary={summary} />
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: /Download PDF/i }));
    expect(await screen.findByText(/Too many requests|Try again/i)).toBeInTheDocument();
  });
});
