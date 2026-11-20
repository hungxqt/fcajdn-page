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
          title="Sự kiện đang ở trạng thái bản nháp"
          description="Thống kê và danh sách đánh giá sẽ khả dụng sau khi sự kiện được công bố và kết thúc."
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
        <h2 className="section-title">Tổng quan đánh giá sự kiện</h2>

        {summaryLoading && !summary ? (
          <LoadingState label="Đang tải thống kê đánh giá..." />
        ) : summaryError ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadSummary()}>
                Thử lại
              </Button>
            }
          >
            {summaryError}
          </Alert>
        ) : summary ? (
          <div className="flex flex-col gap-5">
            <div className="grid-3">
              <div className="stat-card stat-card-compact">
                <div className="stat-label">Tỷ lệ phản hồi</div>
                <div className="stat-value">
                  {summary.overall.rating_count} / {summary.registered_attendee_count}
                </div>
                {responseRatePercent !== null ? (
                  <div className="text-xs text-subtle mt-1 tabular-nums">
                    {responseRatePercent}% người tham dự đã xác nhận
                  </div>
                ) : null}
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">Điểm trung bình sự kiện</div>
                <div className="stat-value">
                  {summary.overall.average_rating !== null
                    ? `${summary.overall.average_rating.toFixed(2)} / 5`
                    : '—'}
                </div>
              </div>

              <div className="stat-card stat-card-compact">
                <div className="stat-label">Số phiên được duyệt</div>
                <div className="stat-value">{summary.sessions.length}</div>
              </div>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase mb-3">
                Phân bố đánh giá chung (1–5 sao)
              </div>
              <div className="feedback-dist-list">
                {STAR_ROWS.map((starKey) => {
                  const count = summary.overall.distribution?.[starKey] ?? 0;
                  return (
                    <div key={starKey} className="feedback-dist-row">
                      <span className="feedback-dist-label tabular-nums">{starKey} sao</span>
                      <progress
                        className="feedback-progress"
                        value={count}
                        max={Math.max(summary.overall.rating_count, 1)}
                        aria-label={`Phân bố ${starKey} sao: ${count} trên ${summary.overall.rating_count}`}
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
                  Thống kê theo từng phiên trình bày
                </div>
                <div className="table-wrap">
                  <table className="table">
                    <thead>
                      <tr>
                        <th>Phiên trình bày</th>
                        <th>Diễn giả</th>
                        <th>Lượt đánh giá</th>
                        <th>Điểm trung bình</th>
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
                              : 'Chưa có đánh giá'}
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
              aria-label="Phạm vi đánh giá"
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
              <option value="event">Đánh giá chung sự kiện</option>
              <option value="sessions">Đánh giá từng phiên</option>
            </NativeSelect>

            {scope === 'sessions' ? (
              <NativeSelect
                aria-label="Lọc theo phiên trình bày"
                className="w-auto"
                value={selectedSubmissionId}
                onChange={(e) => {
                  setSelectedSubmissionId(e.target.value);
                  setPage(1);
                }}
              >
                <option value="">Tất cả phiên trình bày</option>
                {summary?.sessions.map((s) => (
                  <option key={s.submission_id} value={s.submission_id}>
                    {s.topic_title} — {s.speaker_name}
                  </option>
                ))}
              </NativeSelect>
            ) : null}

            <NativeSelect
              aria-label="Lọc theo mức sao"
              className="w-auto"
              value={selectedRating}
              onChange={(e) => {
                setSelectedRating(e.target.value);
                setPage(1);
              }}
            >
              <option value="">Tất cả</option>
              <option value="5">5 sao</option>
              <option value="4">4 sao</option>
              <option value="3">3 sao</option>
              <option value="2">2 sao</option>
              <option value="1">1 sao</option>
            </NativeSelect>
          </div>

          {feedbackList ? (
            <span className="text-xs text-muted tabular-nums">
              {feedbackList.meta.total_items} phản hồi
            </span>
          ) : null}
        </div>
      </Card>

      {listError ? (
        <Alert
          tone="destructive"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadFeedbackList()}>
              Thử lại
            </Button>
          }
        >
          {listError}
        </Alert>
      ) : listLoading && !feedbackList ? (
        <LoadingState label="Đang tải danh sách đánh giá..." />
      ) : !feedbackList || feedbackList.data.length === 0 ? (
        <EmptyState
          title="Chưa có phản hồi nào trong mục này"
          description="Thử thay đổi bộ lọc phạm vi, phiên trình bày hoặc mức sao."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Người tham dự</th>
                  {scope === 'sessions' ? <th>Phiên trình bày</th> : null}
                  <th>Mức đánh giá</th>
                  <th>Nhận xét</th>
                  <th>Thời gian</th>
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
                        <span>{item.rating}/5 sao</span>
                      </Badge>
                    </td>
                    <td className="pre-wrap-break">
                      {item.comment ? (
                        item.comment
                      ) : (
                        <span className="text-subtle">Không có nhận xét</span>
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
