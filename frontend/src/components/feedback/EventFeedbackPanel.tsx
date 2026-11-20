import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Star } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextareaField } from '../ui/FormFields';
import { StarRatingInput } from './StarRatingInput';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { countChars } from '../../lib/validation';
import type {
  ListResponse,
  MyEventFeedbackStateView,
  OwnEventFeedbackView,
  OwnSessionFeedbackView,
  PublicProgramItemView,
} from '../../types/api';
import '../../styles/feedback.css';

export const EVENT_FEEDBACK_COMMENT_MAX = 2000;
export const SESSION_FEEDBACK_COMMENT_MAX = 1000;
export const SESSION_FEEDBACK_PRIVACY_NOTICE =
  'Nhận xét cho từng bài nói được gửi ẩn danh tới diễn giả và hiển thị cho Ban tổ chức.';

interface SessionDraftState {
  rating: number | null;
  comment: string;
  ratingError: string | null;
  commentError: string | null;
  submitError: string | null;
  submitSuccess: string | null;
}

function formatUnavailableNotice(
  reason: string | null,
  closesAt: string | null,
): string {
  switch (reason) {
    case 'window_closed':
    case 'feedback_window_closed':
      return closesAt
        ? `Thời hạn gửi và chỉnh sửa đánh giá đã đóng lúc ${formatEventDateTime(closesAt)}. Bạn vẫn có thể xem lại các đánh giá đã gửi.`
        : 'Thời hạn gửi và chỉnh sửa đánh giá đã kết thúc. Bạn vẫn có thể xem lại các đánh giá đã gửi.';
    case 'attendance_required_for_feedback':
      return 'Sự kiện này yêu cầu xác nhận check-in tham dự để gửi đánh giá.';
    case 'event_not_ended':
      return 'Cổng đánh giá sẽ mở ngay khi sự kiện kết thúc.';
    case 'event_cancelled':
      return 'Sự kiện đã bị hủy nên không nhận đánh giá.';
    case 'feedback_ineligible':
      return 'Chỉ người tham dự đã được xác nhận chỗ mới có thể gửi đánh giá cho sự kiện này.';
    default:
      return closesAt
        ? `Cổng gửi và chỉnh sửa đánh giá hiện đã đóng (hạn cuối: ${formatEventDateTime(closesAt)}).`
        : 'Hiện không thể gửi hoặc chỉnh sửa đánh giá cho sự kiện này.';
  }
}

export interface EventFeedbackPanelProps {
  eventId: string;
  programItems?: PublicProgramItemView[] | null;
  currentUserId?: string | null;
}

export function EventFeedbackPanel({
  eventId,
  programItems,
  currentUserId,
}: EventFeedbackPanelProps) {
  const [state, setState] = useState<MyEventFeedbackStateView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [fetchedSessions, setFetchedSessions] = useState<PublicProgramItemView[]>([]);

  // Overall event feedback draft & submission state
  const [overallRating, setOverallRating] = useState<number | null>(null);
  const [overallComment, setOverallComment] = useState('');
  const [overallRatingError, setOverallRatingError] = useState<string | null>(null);
  const [overallCommentError, setOverallCommentError] = useState<string | null>(null);
  const [overallSubmitError, setOverallSubmitError] = useState<string | null>(null);
  const [overallSuccess, setOverallSuccess] = useState<string | null>(null);
  const [submittingEvent, setSubmittingEvent] = useState(false);
  const submittingEventRef = useRef(false);

  // Per-session feedback drafts & in-flight guards
  const [sessionDrafts, setSessionDrafts] = useState<Record<string, SessionDraftState>>({});
  const [submittingSessionIds, setSubmittingSessionIds] = useState<Set<string>>(() => new Set());
  const submittingSessionRef = useRef<Set<string>>(new Set());
  const reqSeqRef = useRef(0);

  const syncFromServerState = useCallback((next: MyEventFeedbackStateView) => {
    setState(next);
    setOverallRating(next.event_feedback?.overall_rating ?? null);
    setOverallComment(next.event_feedback?.comment ?? '');
    setSessionDrafts((prev) => {
      const updated: Record<string, SessionDraftState> = { ...prev };
      for (const [subId, fb] of Object.entries(next.session_feedbacks ?? {})) {
        if (!fb) continue;
        updated[subId] = {
          rating: fb.rating,
          comment: fb.comment ?? '',
          ratingError: null,
          commentError: null,
          submitError: null,
          submitSuccess: prev[subId]?.submitSuccess ?? null,
        };
      }
      return updated;
    });
  }, []);

  const loadMyFeedback = useCallback(
    async (signal?: AbortSignal) => {
      const reqId = ++reqSeqRef.current;
      setLoading(true);
      setLoadError(null);
      try {
        const res = await apiFetch<MyEventFeedbackStateView>(
          `/api/v1/events/${encodeURIComponent(eventId)}/my-feedback`,
          { signal },
        );
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        syncFromServerState(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== reqSeqRef.current) return;
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [eventId, syncFromServerState],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadMyFeedback(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadMyFeedback]);

  useEffect(() => {
    if (programItems !== undefined) return;
    const controller = new AbortController();
    Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      try {
        const res = await apiFetch<ListResponse<PublicProgramItemView>>(
          `/api/v1/events/${encodeURIComponent(eventId)}/program`,
          {
            query: { page: 1, page_size: 100 },
            signal: controller.signal,
          },
        );
        if (!controller.signal.aborted) {
          setFetchedSessions(res.data);
        }
      } catch {
        // Best-effort fallback when programItems prop is omitted.
      }
    });
    return () => controller.abort();
  }, [eventId, programItems]);

  const sessions = programItems ?? fetchedSessions;

  const getSessionDraft = (submissionId: string): SessionDraftState => {
    if (sessionDrafts[submissionId]) {
      return sessionDrafts[submissionId];
    }
    const existing = state?.session_feedbacks[submissionId];
    return {
      rating: existing?.rating ?? null,
      comment: existing?.comment ?? '',
      ratingError: null,
      commentError: null,
      submitError: null,
      submitSuccess: null,
    };
  };

  const patchSessionDraft = (submissionId: string, patch: Partial<SessionDraftState>) => {
    setSessionDrafts((prev) => ({
      ...prev,
      [submissionId]: {
        ...getSessionDraft(submissionId),
        ...patch,
      },
    }));
  };

  const handleSubmitOverall = async (e: FormEvent) => {
    e.preventDefault();
    if (!state || !state.can_submit || submittingEventRef.current) return;

    setOverallRatingError(null);
    setOverallCommentError(null);
    setOverallSubmitError(null);
    setOverallSuccess(null);

    if (overallRating === null || overallRating < 1 || overallRating > 5) {
      setOverallRatingError('Vui lòng chọn mức đánh giá từ 1 đến 5 sao.');
      return;
    }
    if (overallComment.includes('\0')) {
      setOverallCommentError('Nhận xét chứa ký tự không hợp lệ.');
      return;
    }
    const trimmed = overallComment.trim();
    if (countChars(trimmed) > EVENT_FEEDBACK_COMMENT_MAX) {
      setOverallCommentError(`Nhận xét sự kiện tối đa ${EVENT_FEEDBACK_COMMENT_MAX} ký tự.`);
      return;
    }

    const wasUpdate = Boolean(state.event_feedback);
    submittingEventRef.current = true;
    setSubmittingEvent(true);
    try {
      const saved = await apiFetch<OwnEventFeedbackView>(
        `/api/v1/events/${encodeURIComponent(eventId)}/my-feedback`,
        {
          method: 'PUT',
          body: {
            overall_rating: overallRating,
            comment: trimmed ? trimmed : null,
          },
        },
      );
      setState((prev) => (prev ? { ...prev, event_feedback: saved } : prev));
      setOverallRating(saved.overall_rating);
      setOverallComment(saved.comment ?? '');
      setOverallSuccess(
        wasUpdate ? 'Đã cập nhật đánh giá sự kiện của bạn.' : 'Cảm ơn bạn đã gửi đánh giá sự kiện!',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.overall_rating) setOverallRatingError(fields.overall_rating);
      if (fields.comment) setOverallCommentError(fields.comment);
      setOverallSubmitError(getFriendlyErrorMessage(err));
      if (
        err instanceof ApiError &&
        (err.code === 'feedback_window_closed' || err.code === 'feedback_unavailable')
      ) {
        void loadMyFeedback();
      }
    } finally {
      submittingEventRef.current = false;
      setSubmittingEvent(false);
    }
  };

  const handleSubmitSession = async (e: FormEvent, item: PublicProgramItemView) => {
    e.preventDefault();
    const subId = item.submission_id;
    if (!state || !state.can_submit || submittingSessionRef.current.has(subId)) return;

    const draft = getSessionDraft(subId);
    patchSessionDraft(subId, {
      ratingError: null,
      commentError: null,
      submitError: null,
      submitSuccess: null,
    });

    if (draft.rating === null || draft.rating < 1 || draft.rating > 5) {
      patchSessionDraft(subId, { ratingError: 'Vui lòng chọn mức đánh giá từ 1 đến 5 sao.' });
      return;
    }
    if (draft.comment.includes('\0')) {
      patchSessionDraft(subId, { commentError: 'Nhận xét chứa ký tự không hợp lệ.' });
      return;
    }
    const trimmed = draft.comment.trim();
    if (countChars(trimmed) > SESSION_FEEDBACK_COMMENT_MAX) {
      patchSessionDraft(subId, {
        commentError: `Nhận xét phiên trình bày tối đa ${SESSION_FEEDBACK_COMMENT_MAX} ký tự.`,
      });
      return;
    }

    const wasUpdate = Boolean(state.session_feedbacks[subId]);
    submittingSessionRef.current.add(subId);
    setSubmittingSessionIds((prev) => {
      const next = new Set(prev);
      next.add(subId);
      return next;
    });

    try {
      const saved = await apiFetch<OwnSessionFeedbackView>(
        `/api/v1/events/${encodeURIComponent(eventId)}/program/${encodeURIComponent(subId)}/my-feedback`,
        {
          method: 'PUT',
          body: {
            rating: draft.rating,
            comment: trimmed ? trimmed : null,
          },
        },
      );
      setState((prev) =>
        prev
          ? {
              ...prev,
              session_feedbacks: {
                ...prev.session_feedbacks,
                [subId]: saved,
              },
            }
          : prev,
      );
      patchSessionDraft(subId, {
        rating: saved.rating,
        comment: saved.comment ?? '',
        ratingError: null,
        commentError: null,
        submitError: null,
        submitSuccess: wasUpdate
          ? 'Đã cập nhật đánh giá phiên trình bày.'
          : 'Đã gửi đánh giá cho phiên trình bày.',
      });
    } catch (err) {
      const fields = extractFieldErrors(err);
      patchSessionDraft(subId, {
        ratingError: fields.rating ?? null,
        commentError: fields.comment ?? null,
        submitError: getFriendlyErrorMessage(err),
      });
      if (
        err instanceof ApiError &&
        (err.code === 'feedback_window_closed' || err.code === 'feedback_unavailable')
      ) {
        void loadMyFeedback();
      }
    } finally {
      submittingSessionRef.current.delete(subId);
      setSubmittingSessionIds((prev) => {
        const next = new Set(prev);
        next.delete(subId);
        return next;
      });
    }
  };

  if (loading && !state) {
    return (
      <Card id="feedback">
        <LoadingState label="Đang tải biểu mẫu đánh giá sự kiện..." />
      </Card>
    );
  }

  if (loadError || !state) {
    return (
      <Card id="feedback">
        <Alert
          tone="destructive"
          title="Không tải được thông tin đánh giá"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadMyFeedback()}>
              Thử lại
            </Button>
          }
        >
          {loadError || 'Không thể tải trạng thái đánh giá sự kiện.'}
        </Alert>
      </Card>
    );
  }

  const trimmedOverallCount = countChars(overallComment.trim());

  return (
    <Card id="feedback">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">Đánh giá sự kiện &amp; Phiên trình bày</h2>
          <p className="text-sm text-subtle m-0">
            Chia sẻ phản hồi để Ban tổ chức và các diễn giả cải thiện chất lượng những buổi chia sẻ
            tiếp theo.
          </p>
        </div>
        {state.can_submit ? (
          <Badge tone="outline" className="tabular-nums">
            Hạn đánh giá: {formatEventDateTime(state.closes_at)}
          </Badge>
        ) : (
          <Badge tone="neutral">Chế độ chỉ xem</Badge>
        )}
      </div>

      {!state.can_submit ? (
        <Alert tone="info" className="mt-4">
          {formatUnavailableNotice(state.unavailable_reason, state.closes_at)}
        </Alert>
      ) : null}

      <div className="mt-5">
        <h3 className="card-subtitle">Đánh giá chung về sự kiện</h3>

        {overallSuccess ? (
          <Alert tone="success" className="mb-3">
            {overallSuccess}
          </Alert>
        ) : null}
        {overallSubmitError ? (
          <Alert tone="destructive" className="mb-3">
            {overallSubmitError}
          </Alert>
        ) : null}

        {state.can_submit ? (
          <form className="form-stack" onSubmit={handleSubmitOverall} noValidate>
            <StarRatingInput
              legend="Mức độ hài lòng chung về sự kiện"
              name={`overall-rating-${eventId}`}
              value={overallRating}
              disabled={submittingEvent}
              error={overallRatingError ?? undefined}
              onChange={(val) => {
                setOverallRating(val);
                if (overallRatingError) setOverallRatingError(null);
              }}
            />

            <TextareaField
              id={`event-feedback-comment-${eventId}`}
              label="Nhận xét về sự kiện (tùy chọn)"
              rows={3}
              maxLength={EVENT_FEEDBACK_COMMENT_MAX}
              placeholder="Tổ chức, nội dung chương trình, không gian trao đổi..."
              value={overallComment}
              disabled={submittingEvent}
              error={overallCommentError ?? undefined}
              hint={`Không bắt buộc · tối đa ${EVENT_FEEDBACK_COMMENT_MAX} ký tự (${trimmedOverallCount}/${EVENT_FEEDBACK_COMMENT_MAX}).`}
              onChange={(e) => {
                setOverallComment(e.target.value);
                if (overallCommentError) setOverallCommentError(null);
              }}
            />

            <div>
              <Button
                type="submit"
                variant="primary"
                loading={submittingEvent}
                disabled={submittingEvent}
              >
                {state.event_feedback ? 'Cập nhật đánh giá' : 'Gửi đánh giá'}
              </Button>
            </div>
          </form>
        ) : state.event_feedback ? (
          <div className="feedback-comment-card">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <Badge tone="ink" className="tabular-nums">
                <Star size={12} aria-hidden="true" />
                <span>Đã đánh giá: {state.event_feedback.overall_rating}/5 sao</span>
              </Badge>
              <span className="text-xs text-subtle tabular-nums">
                Cập nhật lúc {formatEventDateTime(state.event_feedback.updated_at)}
              </span>
            </div>
            {state.event_feedback.comment ? (
              <p className="feedback-comment-text">{state.event_feedback.comment}</p>
            ) : (
              <p className="text-xs text-subtle m-0">Không kèm nhận xét văn bản.</p>
            )}
          </div>
        ) : (
          <p className="text-sm text-subtle m-0">
            Bạn chưa gửi đánh giá chung cho sự kiện này.
          </p>
        )}
      </div>

      {sessions.length > 0 ? (
        <div className="mt-6 pt-2 border-top-hairline">
          <h3 className="card-subtitle mb-1">Đánh giá từng phiên trình bày</h3>
          <p className="text-xs text-subtle m-0 mb-3">{SESSION_FEEDBACK_PRIVACY_NOTICE}</p>

          <div className="flex flex-col gap-3">
            {sessions.map((item) => {
              const isOwnSession = Boolean(currentUserId && item.speaker.id === currentUserId);
              const saved = state.session_feedbacks[item.submission_id] ?? null;
              const draft = getSessionDraft(item.submission_id);
              const isSubmittingSession = submittingSessionIds.has(item.submission_id);
              const trimmedSessionChars = countChars(draft.comment.trim());

              return (
                <div key={item.submission_id} className="feedback-session-card">
                  <div className="flex items-start justify-between gap-2 flex-wrap">
                    <div>
                      <div className="font-semibold">{item.topic_title}</div>
                      <div className="text-xs text-muted mt-1">
                        Diễn giả: {item.speaker.name}
                      </div>
                    </div>
                    {saved ? (
                      <Badge tone="ink" className="tabular-nums">
                        <Star size={12} aria-hidden="true" />
                        <span>Đã chấm {saved.rating}/5 sao</span>
                      </Badge>
                    ) : null}
                  </div>

                  {isOwnSession ? (
                    <p className="text-xs text-subtle m-0">
                      Bạn là diễn giả của phiên trình bày này nên không thể tự đánh giá.
                    </p>
                  ) : state.can_submit ? (
                    <form
                      className="form-stack"
                      onSubmit={(e) => void handleSubmitSession(e, item)}
                      noValidate
                    >
                      {draft.submitSuccess ? (
                        <Alert tone="success">{draft.submitSuccess}</Alert>
                      ) : null}
                      {draft.submitError ? (
                        <Alert tone="destructive">{draft.submitError}</Alert>
                      ) : null}

                      <StarRatingInput
                        legend={`Đánh giá phiên: ${item.topic_title}`}
                        name={`session-rating-${item.submission_id}`}
                        value={draft.rating}
                        disabled={isSubmittingSession}
                        error={draft.ratingError ?? undefined}
                        onChange={(val) =>
                          patchSessionDraft(item.submission_id, {
                            rating: val,
                            ratingError: null,
                          })
                        }
                      />

                      <TextareaField
                        id={`session-feedback-comment-${item.submission_id}`}
                        label={`Nhận xét cho phiên "${item.topic_title}" (tùy chọn)`}
                        rows={2}
                        maxLength={SESSION_FEEDBACK_COMMENT_MAX}
                        placeholder="Điểm hữu ích hoặc góp ý xây dựng cho diễn giả..."
                        value={draft.comment}
                        disabled={isSubmittingSession}
                        error={draft.commentError ?? undefined}
                        hint={`Không bắt buộc · tối đa ${SESSION_FEEDBACK_COMMENT_MAX} ký tự (${trimmedSessionChars}/${SESSION_FEEDBACK_COMMENT_MAX}).`}
                        onChange={(e) =>
                          patchSessionDraft(item.submission_id, {
                            comment: e.target.value,
                            commentError: null,
                          })
                        }
                      />

                      <div>
                        <Button
                          type="submit"
                          size="sm"
                          variant={saved ? 'outline' : 'primary'}
                          loading={isSubmittingSession}
                          disabled={isSubmittingSession}
                        >
                          {saved ? 'Cập nhật đánh giá phiên' : 'Gửi đánh giá phiên'}
                        </Button>
                      </div>
                    </form>
                  ) : saved ? (
                    <div className="flex flex-col gap-1">
                      {saved.comment ? (
                        <p className="feedback-comment-text">{saved.comment}</p>
                      ) : (
                        <p className="text-xs text-subtle m-0">Không kèm nhận xét văn bản.</p>
                      )}
                    </div>
                  ) : (
                    <p className="text-xs text-subtle m-0">
                      Chưa gửi đánh giá cho phiên trình bày này.
                    </p>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      ) : null}
    </Card>
  );
}
