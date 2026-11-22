import { useCallback, useEffect, useRef, useState } from 'react';
import { Star } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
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
  const { t } = useI18n();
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
          <h2 className="section-title mb-1">{t('me.feedbackUi.speakerSummaryTitle')}</h2>
          <p className="text-sm text-subtle m-0">
            {t('me.feedbackUi.speakerSummaryDesc')}
          </p>
        </div>
        <Badge tone="outline">{t('me.feedbackUi.anonymousBadge')}</Badge>
      </div>

      <div className="mt-4">
        {loading && !summary ? (
          <LoadingState label={t('me.feedbackUi.speakerSummaryLoading')} />
        ) : error ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadSummary()}>
                {t('common.retry')}
              </Button>
            }
          >
            {error}
          </Alert>
        ) : !summary || !summary.available ? (
          <p className="text-sm text-subtle m-0">
            {t('me.feedbackUi.speakerSummaryUnavailable')}
          </p>
        ) : summary.rating_count === 0 ? (
          <EmptyState
            title={t('me.feedbackUi.speakerSummaryEmptyTitle')}
            description={t('me.feedbackUi.speakerSummaryEmptyDesc')}
          />
        ) : (
          <div className="flex flex-col gap-5">
            <div className="grid-2">
              <div className="stat-card stat-card-compact">
                <div className="stat-label">{t('me.feedbackUi.avgRatingStatLabel')}</div>
                <div className="stat-value">
                  {summary.average_rating !== null ? `${summary.average_rating.toFixed(2)} / 5` : '—'}
                </div>
              </div>
              <div className="stat-card stat-card-compact">
                <div className="stat-label">{t('me.feedbackUi.totalRatingsStatLabel')}</div>
                <div className="stat-value">{summary.rating_count}</div>
              </div>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase mb-3">
                {t('me.feedbackUi.starDistHeading')}
              </div>
              <div className="feedback-dist-list">
                {STAR_ROWS.map((starKey) => {
                  const count = summary.distribution?.[starKey] ?? 0;
                  return (
                    <div key={starKey} className="feedback-dist-row">
                      <span className="feedback-dist-label tabular-nums">
                        {t('me.feedbackUi.starOptionLabel', { star: starKey })}
                      </span>
                      <progress
                        className="feedback-progress"
                        value={count}
                        max={Math.max(summary.rating_count, 1)}
                        aria-label={t('me.feedbackUi.distProgressAria', {
                          star: starKey,
                          count,
                          total: summary.rating_count,
                        })}
                      />
                      <span className="feedback-dist-count tabular-nums">{count}</span>
                    </div>
                  );
                })}
              </div>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase mb-3">
                {t('me.feedbackUi.commentsHeading')}
              </div>
              {!summary.comments_visible ? (
                <p className="text-sm text-subtle m-0">
                  {t('me.feedbackUi.commentsHiddenThreshold')}
                </p>
              ) : summary.comments.length === 0 ? (
                <p className="text-sm text-subtle m-0">
                  {t('me.feedbackUi.noCommentsYet')}
                </p>
              ) : (
                <div className="feedback-comment-list">
                  {summary.comments.map((item, idx) => (
                    <div key={idx} className="feedback-comment-card">
                      <div>
                        <Badge tone="neutral" className="tabular-nums">
                          <Star size={12} aria-hidden="true" />
                          <span>
                            {t('me.feedbackUi.ratingBadgeSimple', { rating: item.rating })}
                          </span>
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
