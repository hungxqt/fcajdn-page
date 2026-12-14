import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { MySpeakerFeedbackDigestPrintPage } from './MySpeakerFeedbackDigestPrintPage';
import type { SpeakerOwnFeedbackSummaryView } from '../../types/api';

const sampleDigest: SpeakerOwnFeedbackSummaryView = {
  submission_id: 'sub-print-1',
  available: true,
  viewer_role: 'speaker',
  rating_count: 5,
  average_rating: 4.8,
  distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 4 },
  min_responses_threshold: 3,
  comments_visible: true,
  comments_suppressed_reason: null,
  comments: [
    { rating: 5, comment: 'Chia sẻ cực kỳ chi tiết về kiến trúc AWS tại Đà Nẵng.' },
  ],
  talk_context: {
    event_id: 'ev-print-1',
    event_title: 'Đà Nẵng — Hội thảo AWS Tiếng Việt',
    event_starts_at: '2026-10-10T01:00:00Z',
    event_ends_at: '2026-10-10T09:00:00Z',
    event_timezone: 'Asia/Ho_Chi_Minh',
    series_title: 'AWS Cloud Club Da Nang',
    location_display: 'FPT Complex Đà Nẵng',
    topic_title: 'Xây dựng Cloud Native App với Rust',
    primary_speaker_name: 'Nguyễn Văn An',
    co_speaker_names: ['Lê Minh Châu'],
    session_starts_at: '2026-10-10T02:00:00Z',
    session_ends_at: '2026-10-10T03:00:00Z',
    session_room: 'Phòng Hội thảo 1',
  },
  session_metrics: {
    rating_count: 5,
    average_rating: 4.8,
    distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 4 },
    qa_questions_count: 6,
    qa_answered_count: 5,
    response_rate_of_event_check_ins_pct: 50.0,
  },
  event_metrics: {
    confirmed_attendee_count: 45,
    checked_in_attendee_count: 10,
    overall_rating_count: 20,
    overall_average_rating: 4.6,
    total_qa_questions_count: 12,
  },
  generated_at: '2026-10-11T00:00:00Z',
};

describe('MySpeakerFeedbackDigestPrintPage (P2-F04)', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders semantic A4 print sheet with Vietnamese context, separate metrics tables, window.print(), and zero inline styles', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify(sampleDigest), { status: 200 }),
    );
    const printSpy = vi.spyOn(window, 'print').mockImplementation(() => undefined);

    const { container } = render(
      <MemoryRouter initialEntries={['/me/speaker-submissions/sub-print-1/feedback-digest/print']}>
        <Routes>
          <Route
            path="/me/speaker-submissions/:submissionId/feedback-digest/print"
            element={<MySpeakerFeedbackDigestPrintPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /Xây dựng Cloud Native App với Rust/i }),
    ).toBeInTheDocument();
    expect(screen.getByText(/Đà Nẵng — Hội thảo AWS Tiếng Việt/i)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /Your session metrics/i })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /Overall event context/i })).toBeInTheDocument();
    expect(screen.getByText(/Chia sẻ cực kỳ chi tiết về kiến trúc AWS tại Đà Nẵng/i)).toBeInTheDocument();

    const tables = container.querySelectorAll('table.digest-metrics-table');
    expect(tables).toHaveLength(3);
    expect(container.querySelector('[style]')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Print \/ Save as PDF/i }));
    expect(printSpy).toHaveBeenCalledTimes(1);
  });

  it('handles 404 access denial cleanly', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'not_found', description: 'Not found' }), {
        status: 404,
      }),
    );

    render(
      <MemoryRouter initialEntries={['/me/speaker-submissions/sub-missing/feedback-digest/print']}>
        <Routes>
          <Route
            path="/me/speaker-submissions/:submissionId/feedback-digest/print"
            element={<MySpeakerFeedbackDigestPrintPage />}
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Feedback digest not found/i)).toBeInTheDocument();
  });
});
