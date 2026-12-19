import { EventPersonName } from "../../pages/admin/event-detail/EventListRow";
import { useCallback, useEffect, useRef, useState } from 'react';
import { Star } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { PaginatedList } from '../ui/PaginatedList';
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
import { AdminEventFeedbackQrCard } from './AdminEventFeedbackQrCard';
import '../../styles/feedback.css';

const STAR_ROWS: Array<keyof FeedbackDistribution> = ['5', '4', '3', '2', '1'];

export interface AdminEventFeedbackTabProps {
  eventId: string;
  eventStatus: EventStatus;
}

export function AdminEventFeedbackTab(props: AdminEventFeedbackTabProps) {
  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <AdminEventFeedbackQrCard key={props.eventId} eventId={props.eventId} />
      <AdminEventFeedbackResults {...props} />
    </div>
  );
}

function AdminEventFeedbackResults({ eventId, eventStatus }: AdminEventFeedbackTabProps) {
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
  const summaryRef = useRef(summary);
  const feedbackListRef = useRef(feedbackList);
  useEffect(() => {
    summaryRef.current = summary;
  }, [summary]);
  useEffect(() => {
    feedbackListRef.current = feedbackList;
  }, [feedbackList]);

  const loadSummary = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (eventStatus === 'draft') {
        setSummaryLoading(false);
        return;
      }
      const reqId = ++summaryReqRef.current;
      const skipSpinner = silent && summaryRef.current !== null;
      if (!skipSpinner) {
        setSummaryLoading(true);
        setSummaryError(null);
      }
      try {
        const res = await apiFetch<AdminEventFeedbackSummaryView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/feedback-summary`,
          { signal },
        );
        if (signal?.aborted || reqId !== summaryReqRef.current) return;
        setSummary(res);
        setSummaryError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== summaryReqRef.current) return;
        if (!skipSpinner) setSummaryError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === summaryReqRef.current && !skipSpinner) {
          setSummaryLoading(false);
        }
      }
    },
    [eventId, eventStatus],
  );

  const loadFeedbackList = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (eventStatus === 'draft') {
        setListLoading(false);
        return;
      }
      const reqId = ++listReqRef.current;
      const skipSpinner = silent && feedbackListRef.current !== null;
      if (!skipSpinner) {
        setListLoading(true);
        setListError(null);
      }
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
              page_size: 10,
            },
            signal,
          },
        );
        if (signal?.aborted || reqId !== listReqRef.current) return;
        setFeedbackList(res);
        setListError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== listReqRef.current) return;
        if (!skipSpinner) setListError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === listReqRef.current && !skipSpinner) {
          setListLoading(false);
        }
      }
    },
    [eventId, eventStatus, scope, selectedSubmissionId, selectedRating, page],
  );

  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:feedback`],
    enabled: Boolean(eventId) && eventStatus !== 'draft',
    onEvent: () => {
      void loadSummary(undefined, true);
      void loadFeedbackList(undefined, true);
    },
    onResync: () => {
      void loadSummary(undefined, true);
      void loadFeedbackList(undefined, true);
    },
  });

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

  if (
    summary && !summaryLoading && !summaryError &&
    summary.overall.rating_count === 0 &&
    summary.sessions.every((session) => session.rating_count === 0) &&
    !feedbackList?.meta.total_items
  ) {
    return (
      <Card compact>
        <EmptyState title="No feedback yet" />
      </Card>
    );
  }

  const responseRatePercent =
    summary && summary.registered_attendee_count > 0
      ? Math.round((summary.overall.rating_count / summary.registered_attendee_count) * 100)
      : null;

  return (
    <>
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
            {summary.overall.rating_count > 0 ? (
              <>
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
                            max={summary.overall.rating_count}
                            aria-label={`Rating distribution, ${starKey} stars: ${count} of ${summary.overall.rating_count}`}
                          />
                          <span className="feedback-dist-count tabular-nums">{count}</span>
                        </div>
                      );
                    })}
                  </div>
                </div>
              </>
            ) : null}

            {summary.sessions.length > 0 ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase mb-3">
                  Statistics by session
                </div>
                <div className="table-wrap max-h-64 overflow-auto" role="region" aria-label="Statistics by session" tabIndex={0}>
                  <table className="table table-fixed [&_td]:py-1.5">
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
                          <td className="truncate font-medium" title={s.topic_title}>{s.topic_title}</td>
                          <td className="truncate"><EventPersonName id={s.speaker_profile_id} name={s.speaker_name} /></td>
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
              className="max-w-full w-auto"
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
                className="max-w-full w-auto"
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
              className="max-w-full w-auto"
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
      ) : (summaryLoading && !summary) || (listLoading && !feedbackList) ? (
        <LoadingState label="Loading feedback…" />
      ) : !feedbackList || feedbackList.data.length === 0 ? (
        <EmptyState
          title="No matching feedback"
          description="Try changing the scope, session, or star filter."
        />
      ) : (
        <PaginatedList meta={feedbackList.meta} onPageChange={setPage}>
          <ul className="ui-m-0 grid list-none gap-2 p-0">
            {feedbackList.data.map((item) => (
              <li key={item.id} className="grid min-w-0 gap-1 rounded-md border border-solid border-border-hairline bg-surface-base p-2.5 sm:grid-cols-[minmax(0,1fr)_auto_auto] sm:items-start sm:gap-x-3">
                <div className="min-w-0 text-sm font-medium">
                  <EventPersonName id={item.attendee.id} name={item.attendee.name} />
                  {scope === 'sessions' && item.submission ? (
                    <div className="flex min-w-0 gap-2 text-xs font-normal text-text-muted">
                      <span className="truncate" title={item.submission.topic_title}>{item.submission.topic_title}</span>
                      <EventPersonName id={item.submission.speaker_profile_id} name={item.submission.speaker_name} />
                    </div>
                  ) : null}
                </div>
                <Badge tone="ink" className="w-fit tabular-nums">
                  <Star size={12} aria-hidden="true" />
                  <span>{item.rating}/5 stars</span>
                </Badge>
                <time className="text-xs text-text-muted tabular-nums" dateTime={item.updated_at || item.created_at}>
                  {formatEventDateTime(item.updated_at || item.created_at)}
                </time>
                {item.comment ? (
                  <details className="group min-w-0 text-sm text-text-muted sm:col-span-3">
                    <summary className="min-h-control-sm cursor-pointer py-1.5">
                      <span className="inline-block max-w-11/12 truncate align-middle group-open:overflow-visible group-open:text-clip group-open:whitespace-pre-wrap group-open:wrap-anywhere" title={item.comment}>
                        {item.comment}
                      </span>
                    </summary>
                  </details>
                ) : null}
              </li>
            ))}
          </ul>
        </PaginatedList>
      )}
    </>
  );
}
