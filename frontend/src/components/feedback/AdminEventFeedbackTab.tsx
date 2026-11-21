import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { Star } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { NativeSelect } from '../ui/NativeSelect';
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
          title="Event is a draft"
          description="Statistics and feedback will be available after the event is published and completed."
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
        <h2 className="section-title">Event feedback overview</h2>

        {summaryLoading && !summary ? (
          <LoadingState label="Loading feedback statistics…" />
        ) : summaryError ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadSummary()}>
                Try again
              </Button>
            }
          >
            {summaryError}
          </Alert>
        ) : summary ? (
          <div className="flex flex-col gap-5">
            <div className="grid-3">
              <div className="stat-card stat-card-compact">
                <div className="stat-label">Response rate</div>
                <div className="stat-value">
                  {summary.overall.rating_count} / {summary.registered_attendee_count}
                </div>
                {responseRatePercent !== null ? (
                  <div className="text-xs text-subtle mt-1 tabular-nums">
                    {responseRatePercent}% of confirmed attendees
                  </div>
                ) : null}
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">Average event rating</div>
                <div className="stat-value">
                  {summary.overall.average_rating !== null
                    ? `${summary.overall.average_rating.toFixed(2)} / 5`
                    : '—'}
                </div>
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">Approved sessions</div>
                <div className="stat-value">{summary.sessions.length}</div>
              </div>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase mb-3">
                Overall rating distribution (1–5 stars)
              </div>
              <div className="feedback-dist-list">
                {STAR_ROWS.map((starKey) => {
                  const count = summary.overall.distribution?.[starKey] ?? 0;
                  return (
                    <div key={starKey} className="feedback-dist-row">
                      <span className="feedback-dist-label tabular-nums">{starKey}-star</span>
                      <progress
                        className="feedback-progress"
                        value={count}
                        max={Math.max(summary.overall.rating_count, 1)}
                        aria-label={`Rating distribution, ${starKey} stars: ${count} of ${summary.overall.rating_count}`}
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
                  Statistics by session
                </div>
                <div className="table-wrap">
                  <table className="table">
                    <thead>
                      <tr>
                        <th>Session</th>
                        <th>Speaker</th>
                        <th>Ratings</th>
                        <th>Average rating</th>
                      </tr>
                    </thead>
                    <tbody>
                      {summary.sessions.map((s) => (
                        <tr key={s.submission_id}>
                          <td className="font-medium">{s.topic_title}</td>
                          <td>{s.speaker_name}</td>
                          <td className="tabular-nums">{s.rating_count}</td>
                          <td className="tabular-nums">
                            {s.average_rating !== null
                              ? `${s.average_rating.toFixed(2)} / 5`
                              : 'No ratings yet'}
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
            <NativeSelect
              aria-label="Feedback scope"
              className="w-auto"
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
              <option value="event">Overall event feedback</option>
              <option value="sessions">Session feedback</option>
            </NativeSelect>

            {scope === 'sessions' ? (
              <NativeSelect
                aria-label="Filter by session"
                className="w-auto"
                value={selectedSubmissionId}
                onChange={(e) => {
                  setSelectedSubmissionId(e.target.value);
                  setPage(1);
                }}
              >
                <option value="">All sessions</option>
                {summary?.sessions.map((s) => (
                  <option key={s.submission_id} value={s.submission_id}>
                    {s.topic_title} — {s.speaker_name}
                  </option>
                ))}
              </NativeSelect>
            ) : null}

            <NativeSelect
              aria-label="Filter by star rating"
              className="w-auto"
              value={selectedRating}
              onChange={(e) => {
                setSelectedRating(e.target.value);
                setPage(1);
              }}
            >
              <option value="">All</option>
              <option value="5">5 stars</option>
              <option value="4">4 stars</option>
              <option value="3">3 stars</option>
              <option value="2">2 stars</option>
              <option value="1">1 star</option>
            </NativeSelect>
          </div>

          {feedbackList ? (
            <span className="text-xs text-muted tabular-nums">
              {feedbackList.meta.total_items} feedback entries
            </span>
          ) : null}
        </div>
      </Card>

      {listError ? (
        <Alert
          tone="destructive"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadFeedbackList()}>
              Try again
            </Button>
          }
        >
          {listError}
        </Alert>
      ) : listLoading && !feedbackList ? (
        <LoadingState label="Loading feedback…" />
      ) : !feedbackList || feedbackList.data.length === 0 ? (
        <EmptyState
          title="No feedback yet"
          description="Try changing the scope, session, or star filter."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Attendee</th>
                  {scope === 'sessions' ? <th>Session</th> : null}
                  <th>Rating</th>
                  <th>Comment</th>
                  <th>Time</th>
                </tr>
              </thead>
              <tbody>
                {feedbackList.data.map((item) => (
                  <tr key={item.id}>
                    <td>
                      <Link
                        to={`/admin/users/${encodeURIComponent(item.attendee.id)}`}
                        className="font-medium link-underline"
                      >
                        {item.attendee.name}
                      </Link>
                    </td>
                    {scope === 'sessions' ? (
                      <td>
                        {item.submission ? (
                          <div>
                            <div className="font-medium">{item.submission.topic_title}</div>
                            <div className="text-xs text-muted">{item.submission.speaker_name}</div>
                          </div>
                        ) : (
                          '—'
                        )}
                      </td>
                    ) : null}
                    <td>
                      <Badge tone="ink" className="tabular-nums">
                        <Star size={12} aria-hidden="true" />
                        <span>{item.rating}/5 stars</span>
                      </Badge>
                    </td>
                    <td className="pre-wrap-break">
                      {item.comment ? (
                        item.comment
                      ) : (
                        <span className="text-subtle">No comment</span>
                      )}
                    </td>
                    <td className="text-xs text-muted tabular-nums">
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
