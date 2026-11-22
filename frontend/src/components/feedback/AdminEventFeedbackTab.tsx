import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { Star } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type {
  AdminEventFeedbackSummaryView,
  AdminFeedbackListResponse,
  AdminFeedbackScope,
  EventStatus,
  FeedbackDistribution,
} from '../../types/api';
import '../../styles/feedback.css';

const STAR_ROWS: Array<keyof FeedbackDistribution> = ['5', '4', '3', '2', '1'];

export interface AdminEventFeedbackTabProps {
  eventId: string;
  eventStatus: EventStatus;
}

export function AdminEventFeedbackTab({ eventId, eventStatus }: AdminEventFeedbackTabProps) {
  const { t } = useI18n();
  const [summary, setSummary] = useState<AdminEventFeedbackSummaryView | null>(null);
  const [summaryLoading, setSummaryLoading] = useState(true);
  const [summaryError, setSummaryError] = useState<string | null>(null);

  const [scope, setScope] = useState<AdminFeedbackScope>('event');
  const [selectedSubmissionId, setSelectedSubmissionId] = useState('');
  const [selectedRating, setSelectedRating] = useState('');
  const [page, setPage] = useState(1);

  const [feedbackList, setFeedbackList] = useState<AdminFeedbackListResponse | null>(null);
  const [listLoading, setListLoading] = useState(true);
  const [listError, setListError] = useState<string | null>(null);

  const summaryReqRef = useRef(0);
  const listReqRef = useRef(0);

  const loadSummary = useCallback(
    async (signal?: AbortSignal) => {
      if (eventStatus === 'draft') {
        setSummaryLoading(false);
        return;
      }
      const reqId = ++summaryReqRef.current;
      setSummaryLoading(true);
      setSummaryError(null);
      try {
        const res = await apiFetch<AdminEventFeedbackSummaryView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/feedback-summary`,
          { signal },
        );
        if (signal?.aborted || reqId !== summaryReqRef.current) return;
        setSummary(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== summaryReqRef.current) return;
        setSummaryError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === summaryReqRef.current) {
          setSummaryLoading(false);
        }
      }
    },
    [eventId, eventStatus],
  );

  const loadFeedbackList = useCallback(
    async (signal?: AbortSignal) => {
      if (eventStatus === 'draft') {
        setListLoading(false);
        return;
      }
      const reqId = ++listReqRef.current;
      setListLoading(true);
      setListError(null);
      try {
        const res = await apiFetch<AdminFeedbackListResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/feedback`,
          {
            query: {
              scope,
              ...(scope === 'sessions' && selectedSubmissionId
                ? { submission_id: selectedSubmissionId }
                : {}),
              ...(selectedRating ? { rating: Number(selectedRating) } : {}),
              page,
              page_size: 20,
            },
            signal,
          },
        );
        if (signal?.aborted || reqId !== listReqRef.current) return;
        setFeedbackList(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== listReqRef.current) return;
        setListError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === listReqRef.current) {
          setListLoading(false);
        }
      }
    },
    [eventId, eventStatus, scope, selectedSubmissionId, selectedRating, page],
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

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadFeedbackList(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadFeedbackList]);

  if (eventStatus === 'draft') {
    return (
      <Card>
        <EmptyState
          title={t('admin.feedbackTab.draftTitle')}
          description={t('admin.feedbackTab.draftDesc')}
        />
      </Card>
    );
  }

  const responseRatePercent =
    summary && summary.registered_attendee_count > 0
      ? Math.round((summary.overall.rating_count / summary.registered_attendee_count) * 100)
      : null;

  return (
    <div className="flex flex-col gap-4">
      <Card>
        <h2 className="section-title">{t('admin.feedbackTab.overviewHeading')}</h2>

        {summaryLoading && !summary ? (
          <LoadingState label={t('admin.feedbackTab.loading')} />
        ) : summaryError ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadSummary()}>
                {t('common.retry')}
              </Button>
            }
          >
            {summaryError}
          </Alert>
        ) : summary ? (
          <div className="flex flex-col gap-5">
            <div className="grid-3">
              <div className="stat-card stat-card-compact">
                <div className="stat-label">{t('admin.feedbackTab.responseRateLabel')}</div>
                <div className="stat-value">
                  {summary.overall.rating_count} / {summary.registered_attendee_count}
                </div>
                {responseRatePercent !== null ? (
                  <div className="text-xs text-subtle mt-1 tabular-nums">
                    {t('admin.feedbackTab.responseRateSub', { pct: responseRatePercent })}
                  </div>
                ) : null}
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">{t('admin.feedbackTab.avgLabel')}</div>
                <div className="stat-value">
                  {summary.overall.average_rating !== null
                    ? `${summary.overall.average_rating.toFixed(2)} / 5`
                    : t('common.emptyDash')}
                </div>
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">{t('admin.feedbackTab.approvedSessionsLabel')}</div>
                <div className="stat-value">{summary.sessions.length}</div>
              </div>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase mb-3">
                {t('admin.feedbackTab.distHeading')}
              </div>
              <div className="feedback-dist-list">
                {STAR_ROWS.map((starKey) => {
                  const count = summary.overall.distribution?.[starKey] ?? 0;
                  return (
                    <div key={starKey} className="feedback-dist-row">
                      <span className="feedback-dist-label tabular-nums">
                        {t('admin.feedbackTab.starLevel', { stars: starKey })}
                      </span>
                      <progress
                        className="feedback-progress"
                        value={count}
                        max={Math.max(summary.overall.rating_count, 1)}
                        aria-label={t('admin.feedbackTab.distAria', {
                          stars: starKey,
                          count,
                          total: summary.overall.rating_count,
                        })}
                      />
                      <span className="feedback-dist-count tabular-nums">{count}</span>
                    </div>
                  );
                })}
              </div>
            </div>

            {summary.sessions.length > 0 ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase mb-3">
                  {t('admin.feedbackTab.sessionsHeading')}
                </div>
                <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.feedbackSessions')}>
                  <table className="table table-responsive-cards">
                    <thead>
                      <tr>
                        <th scope="col">{t('tables.cols.session')}</th>
                        <th scope="col">{t('tables.cols.speaker')}</th>
                        <th scope="col">{t('tables.cols.ratingCount')}</th>
                        <th scope="col">{t('tables.cols.avgRating')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {summary.sessions.map((s) => (
                        <tr key={s.submission_id}>
                          <td data-label={t('tables.cols.session')} className="font-medium">{s.topic_title}</td>
                          <td data-label={t('tables.cols.speaker')}>{s.speaker_name}</td>
                          <td data-label={t('tables.cols.ratingCount')} className="tabular-nums">{s.rating_count}</td>
                          <td data-label={t('tables.cols.avgRating')} className="tabular-nums">
                            {s.average_rating !== null
                              ? `${s.average_rating.toFixed(2)} / 5`
                              : t('admin.feedbackTab.noRatingYet')}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            ) : null}
          </div>
        ) : null}
      </Card>

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label={t('admin.feedbackTab.scopeAria')}
              className="select select-inline"
              value={scope}
              onChange={(e) => {
                const nextScope = e.target.value as AdminFeedbackScope;
                setScope(nextScope);
                if (nextScope === 'event') {
                  setSelectedSubmissionId('');
                }
                setPage(1);
              }}
            >
              <option value="event">{t('admin.feedbackTab.eventType')}</option>
              <option value="sessions">{t('admin.feedbackTab.scopeSessions')}</option>
            </select>

            {scope === 'sessions' ? (
              <select
                aria-label={t('admin.feedbackTab.sessionAria')}
                className="select select-inline"
                value={selectedSubmissionId}
                onChange={(e) => {
                  setSelectedSubmissionId(e.target.value);
                  setPage(1);
                }}
              >
                <option value="">{t('admin.feedbackTab.allSessions')}</option>
                {summary?.sessions.map((s) => (
                  <option key={s.submission_id} value={s.submission_id}>
                    {s.topic_title} — {s.speaker_name}
                  </option>
                ))}
              </select>
            ) : null}

            <select
              aria-label={t('admin.feedbackTab.ratingAria')}
              className="select select-inline"
              value={selectedRating}
              onChange={(e) => {
                setSelectedRating(e.target.value);
                setPage(1);
              }}
            >
              <option value="">{t('common.all')}</option>
              <option value="5">{t('admin.feedbackTab.starLevel', { stars: 5 })}</option>
              <option value="4">{t('admin.feedbackTab.starLevel', { stars: 4 })}</option>
              <option value="3">{t('admin.feedbackTab.starLevel', { stars: 3 })}</option>
              <option value="2">{t('admin.feedbackTab.starLevel', { stars: 2 })}</option>
              <option value="1">{t('admin.feedbackTab.starLevel', { stars: 1 })}</option>
            </select>
          </div>

          {feedbackList ? (
            <span className="text-xs text-muted tabular-nums">
              {t('admin.feedbackTab.feedbackCount', { count: feedbackList.meta.total_items })}
            </span>
          ) : null}
        </div>
      </Card>

      {listError ? (
        <Alert
          tone="destructive"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadFeedbackList()}>
              {t('common.retry')}
            </Button>
          }
        >
          {listError}
        </Alert>
      ) : listLoading && !feedbackList ? (
        <LoadingState label={t('admin.feedbackTab.loadingList')} />
      ) : !feedbackList || feedbackList.data.length === 0 ? (
        <EmptyState
          title={t('admin.feedbackTab.emptyListTitle')}
          description={t('admin.feedbackTab.emptyListDesc')}
        />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.feedbackList')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.attendee')}</th>
                  {scope === 'sessions' ? <th scope="col">{t('tables.cols.session')}</th> : null}
                  <th scope="col">{t('tables.cols.rating')}</th>
                  <th scope="col">{t('tables.cols.comment')}</th>
                  <th scope="col">{t('tables.cols.time')}</th>
                </tr>
              </thead>
              <tbody>
                {feedbackList.data.map((item) => (
                  <tr key={item.id}>
                    <td data-label={t('tables.cols.attendee')}>
                      <Link
                        to={`/admin/users/${encodeURIComponent(item.attendee.id)}`}
                        className="font-medium link-underline"
                      >
                        {item.attendee.name}
                      </Link>
                    </td>
                    {scope === 'sessions' ? (
                      <td data-label={t('tables.cols.session')}>
                        {item.submission ? (
                          <div>
                            <div className="font-medium">{item.submission.topic_title}</div>
                            <div className="text-xs text-muted">{item.submission.speaker_name}</div>
                          </div>
                        ) : (
                          t('common.emptyDash')
                        )}
                      </td>
                    ) : null}
                    <td data-label={t('tables.cols.rating')}>
                      <Badge tone="ink" className="tabular-nums">
                        <Star size={12} aria-hidden="true" />
                        <span>{t('admin.feedbackTab.ratingStarCell', { rating: item.rating })}</span>
                      </Badge>
                    </td>
                    <td data-label={t('tables.cols.comment')} className="pre-wrap-break">
                      {item.comment ? (
                        item.comment
                      ) : (
                        <span className="text-subtle">{t('admin.feedbackTab.noCommentCell')}</span>
                      )}
                    </td>
                    <td data-label={t('tables.cols.time')} className="text-xs text-muted tabular-nums">
                      {formatEventDateTime(item.updated_at || item.created_at)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <Pagination meta={feedbackList.meta} onPageChange={setPage} />
        </>
      )}
    </div>
  );
}
