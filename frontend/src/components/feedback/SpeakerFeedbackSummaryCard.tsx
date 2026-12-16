import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { Download, FileText, Printer, Star } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import {
  downloadSpeakerFeedbackDigestMarkdown,
  downloadSpeakerFeedbackDigestPdf,
  getMySpeakerFeedbackSummary,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { FeedbackDistribution, SpeakerOwnFeedbackSummaryView } from '../../types/api';
import '../../styles/feedback.css';
import '../../styles/print-digest.css';

const STAR_ROWS: Array<keyof FeedbackDistribution> = ['5', '4', '3', '2', '1'];

export interface SpeakerFeedbackSummaryCardProps {
  submissionId: string;
  initialSummary?: SpeakerOwnFeedbackSummaryView | null;
}

export function SpeakerFeedbackSummaryCard({
  submissionId,
  initialSummary = null,
}: SpeakerFeedbackSummaryCardProps) {
  const hasInitialSummary = Boolean(
    initialSummary && initialSummary.submission_id === submissionId,
  );
  const [fetchedSummary, setFetchedSummary] = useState<SpeakerOwnFeedbackSummaryView | null>(null);
  const [loading, setLoading] = useState(!hasInitialSummary);
  const [error, setError] = useState<string | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);
  const [downloadingFormat, setDownloadingFormat] = useState<'md' | 'pdf' | null>(null);
  const reqSeqRef = useRef(0);
  const fetchedSummaryRef = useRef(fetchedSummary);
  useEffect(() => {
    fetchedSummaryRef.current = fetchedSummary;
  }, [fetchedSummary]);

  const loadSummary = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const reqId = ++reqSeqRef.current;
      const skipSpinner = silent && fetchedSummaryRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await getMySpeakerFeedbackSummary(submissionId, signal);
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        setFetchedSummary(res);
        setError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        if (!skipSpinner) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [submissionId],
  );

  useEffect(() => {
    if (hasInitialSummary) return;
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSummary(controller.signal);
      }
    });
    return () => controller.abort();
  }, [hasInitialSummary, loadSummary]);

  const summary =
    hasInitialSummary && initialSummary
      ? initialSummary
      : fetchedSummary?.submission_id === submissionId
        ? fetchedSummary
        : null;

  const feedbackEventId = summary?.talk_context?.event_id ?? null;

  useEventStream({
    module: 'realtime.speaker_proposals',
    topics: ['me:submissions'],
    enabled: Boolean(submissionId && !hasInitialSummary),
    onEvent: () => void loadSummary(undefined, true),
    onResync: () => void loadSummary(undefined, true),
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: feedbackEventId ? [`event:${feedbackEventId}:feedback`] : [],
    enabled: Boolean(feedbackEventId && !hasInitialSummary),
    onEvent: () => void loadSummary(undefined, true),
    onResync: () => void loadSummary(undefined, true),
  });

  const handleDownload = async (format: 'md' | 'pdf') => {
    if (downloadingFormat) return;
    setDownloadingFormat(format);
    setExportError(null);
    try {
      if (format === 'md') {
        await downloadSpeakerFeedbackDigestMarkdown(submissionId);
      } else {
        await downloadSpeakerFeedbackDigestPdf(submissionId);
      }
    } catch (err) {
      setExportError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingFormat(null);
    }
  };

  const printRoute = `/me/speaker-submissions/${encodeURIComponent(submissionId)}/feedback-digest/print`;
  const sessionMetrics = summary?.session_metrics;
  const eventMetrics = summary?.event_metrics;

  return (
    <Card>
      <div className="digest-section-header">
        <div>
          <h2 className="section-title mb-1">Anonymous feedback from attendees</h2>
          <p className="text-sm text-subtle m-0 digest-prose">
            All ratings and comments below are strictly anonymized and omit attendee identities or
            submission times.
          </p>
        </div>
        <div className="digest-export-actions">
          {summary?.viewer_role === 'co_speaker' ? (
            <Badge tone="neutral">Co-speaker view</Badge>
          ) : null}
          <Badge tone="outline">Anonymous</Badge>
        </div>
      </div>

      {summary?.available ? (
        <div className="digest-export-actions mt-4" role="group" aria-label="Feedback digest exports">
          <Button
            type="button"
            size="sm"
            variant="outline"
            loading={downloadingFormat === 'md'}
            disabled={downloadingFormat !== null}
            onClick={() => void handleDownload('md')}
          >
            <FileText size={14} aria-hidden="true" />
            Download Markdown (.md)
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            loading={downloadingFormat === 'pdf'}
            disabled={downloadingFormat !== null}
            onClick={() => void handleDownload('pdf')}
          >
            <Download size={14} aria-hidden="true" />
            Download PDF (.pdf)
          </Button>
          <Button asChild size="sm" variant="secondary">
            <Link to={printRoute}>
              <Printer size={14} aria-hidden="true" />
              Print / Save PDF
            </Link>
          </Button>
        </div>
      ) : null}

      {exportError ? (
        <div className="mt-3">
          <Alert tone="destructive">{exportError}</Alert>
        </div>
      ) : null}

      <div className="mt-4">
        {loading && !summary ? (
          <LoadingState label="Loading attendee feedback…" />
        ) : error ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadSummary()}>
                Try again
              </Button>
            }
          >
            {error}
          </Alert>
        ) : !summary || !summary.available ? (
          <p className="text-sm text-subtle m-0">
            Attendee feedback will appear after the talk is approved and the event ends.
          </p>
        ) : (
          <div className="flex flex-col gap-5">
            <div className="digest-context-split">
              <section className="digest-panel" aria-label="Your session metrics">
                <h3 className="digest-panel-heading">Your session metrics</h3>
                {summary.rating_count === 0 ? (
                  <EmptyState
                    title="No ratings for this talk yet"
                    description="When attendees submit feedback after the event, anonymous statistics and comments will appear here."
                  />
                ) : (
                  <dl className="digest-kv-list">
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Average rating</dt>
                      <dd className="digest-kv-value">
                        {summary.average_rating !== null
                          ? `${summary.average_rating.toFixed(2)} / 5`
                          : '—'}
                      </dd>
                    </div>
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Session responses</dt>
                      <dd className="digest-kv-value">{summary.rating_count}</dd>
                    </div>
                    {sessionMetrics ? (
                      <>
                        <div className="digest-kv-item">
                          <dt className="digest-kv-label">Check-in response rate</dt>
                          <dd className="digest-kv-value">
                            {sessionMetrics.response_rate_of_event_check_ins_pct !== null
                              ? `${sessionMetrics.response_rate_of_event_check_ins_pct.toFixed(1)}%`
                              : 'Not tracked'}
                          </dd>
                        </div>
                        <div className="digest-kv-item">
                          <dt className="digest-kv-label">Session Q&amp;A</dt>
                          <dd className="digest-kv-value">
                            {sessionMetrics.qa_questions_count} ({sessionMetrics.qa_answered_count}{' '}
                            answered)
                          </dd>
                        </div>
                      </>
                    ) : null}
                  </dl>
                )}
              </section>

              {eventMetrics ? (
                <section
                  className="digest-panel digest-panel-event"
                  aria-label="Overall event context"
                >
                  <h3 className="digest-panel-heading">Overall event context</h3>
                  <p className="text-xs text-subtle m-0 digest-prose">
                    Event-wide attendance and aggregate scores, kept separate from your talk scores.
                  </p>
                  <dl className="digest-kv-list">
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Confirmed attendees</dt>
                      <dd className="digest-kv-value">{eventMetrics.confirmed_attendee_count}</dd>
                    </div>
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Checked-in attendees</dt>
                      <dd className="digest-kv-value">
                        {eventMetrics.checked_in_attendee_count !== null
                          ? eventMetrics.checked_in_attendee_count
                          : 'Not tracked'}
                      </dd>
                    </div>
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Overall event rating</dt>
                      <dd className="digest-kv-value">
                        {eventMetrics.overall_average_rating !== null
                          ? `${eventMetrics.overall_average_rating.toFixed(2)} / 5`
                          : '—'}{' '}
                        <span className="text-xs font-normal text-subtle">
                          ({eventMetrics.overall_rating_count} ratings)
                        </span>
                      </dd>
                    </div>
                    <div className="digest-kv-item">
                      <dt className="digest-kv-label">Total event Q&amp;A</dt>
                      <dd className="digest-kv-value">{eventMetrics.total_qa_questions_count}</dd>
                    </div>
                  </dl>
                </section>
              ) : null}
            </div>

            {summary.rating_count > 0 ? (
              <>
                <div>
                  <div className="text-xs font-semibold text-subtle uppercase mb-3">
                    Star rating distribution
                  </div>
                  <div className="feedback-dist-list">
                    {STAR_ROWS.map((starKey) => {
                      const count = summary.distribution?.[starKey] ?? 0;
                      return (
                        <div key={starKey} className="feedback-dist-row">
                          <span className="feedback-dist-label tabular-nums">{starKey}-star</span>
                          <progress
                            className="feedback-progress"
                            value={count}
                            max={Math.max(summary.rating_count, 1)}
                            aria-label={`Rating distribution, ${starKey} stars: ${count} of ${summary.rating_count}`}
                          />
                          <span className="feedback-dist-count tabular-nums">{count}</span>
                        </div>
                      );
                    })}
                  </div>
                </div>

                <div>
                  <div className="text-xs font-semibold text-subtle uppercase mb-3">
                    Anonymous comments
                  </div>
                  {!summary.comments_visible ? (
                    <p className="text-sm text-subtle m-0 digest-prose">
                      Written comments stay hidden until enough feedback has been received to
                      protect attendee anonymity (minimum {summary.min_responses_threshold ?? 3}{' '}
                      session responses; {summary.rating_count} received so far).
                    </p>
                  ) : summary.comments.length === 0 ? (
                    <p className="text-sm text-subtle m-0">
                      No written comments from attendees yet.
                    </p>
                  ) : (
                    <div className="feedback-comment-list">
                      {summary.comments.map((item, idx) => (
                        <div key={idx} className="feedback-comment-card">
                          <div>
                            <Badge tone="neutral" className="tabular-nums">
                              <Star size={12} aria-hidden="true" />
                              <span>{item.rating}/5 stars</span>
                            </Badge>
                          </div>
                          <p className="feedback-comment-text">{item.comment}</p>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </>
            ) : null}
          </div>
        )}
      </div>
    </Card>
  );
}
