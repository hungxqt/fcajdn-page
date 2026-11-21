import { useCallback, useEffect, useRef, useState } from 'react';
import { Star } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { FeedbackDistribution, SpeakerOwnFeedbackSummaryView } from '../../types/api';
import '../../styles/feedback.css';

const STAR_ROWS: Array<keyof FeedbackDistribution> = ['5', '4', '3', '2', '1'];

export interface SpeakerFeedbackSummaryCardProps {
  submissionId: string;
}

export function SpeakerFeedbackSummaryCard({ submissionId }: SpeakerFeedbackSummaryCardProps) {
  const [summary, setSummary] = useState<SpeakerOwnFeedbackSummaryView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const reqSeqRef = useRef(0);

  const loadSummary = useCallback(
    async (signal?: AbortSignal) => {
      const reqId = ++reqSeqRef.current;
      setLoading(true);
      setError(null);
      try {
        const res = await apiFetch<SpeakerOwnFeedbackSummaryView>(
          `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/feedback-summary`,
          { signal },
        );
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        setSummary(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        setError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [submissionId],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSummary(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadSummary]);

  return (
    <Card>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">Anonymous feedback from attendees</h2>
          <p className="text-sm text-subtle m-0">
            All ratings and comments below are fully anonymous to keep feedback objective.
          </p>
        </div>
        <Badge tone="outline">Anonymous</Badge>
      </div>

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
            Attendee feedback will appear after the event ends.
          </p>
        ) : summary.rating_count === 0 ? (
          <EmptyState
            title="No ratings for this talk yet"
            description="When attendees submit feedback after the event, anonymous statistics and comments will appear here."
          />
        ) : (
          <div className="flex flex-col gap-5">
            <div className="grid-2">
              <div className="stat-card stat-card-compact">
                <div className="stat-label">Average rating</div>
                <div className="stat-value">
                  {summary.average_rating !== null ? `${summary.average_rating.toFixed(2)} / 5` : '—'}
                </div>
              </div>
              <div className="stat-card stat-card-compact">
                <div className="stat-label">Total ratings</div>
                <div className="stat-value">{summary.rating_count}</div>
              </div>
            </div>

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
                <p className="text-sm text-subtle m-0">
                  Written comments stay hidden until enough feedback has been received to protect
                  attendee anonymity.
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
          </div>
        )}
      </div>
    </Card>
  );
}
