import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Star } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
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
  locale: 'vi' | 'en',
  reason: string | null,
  closesAt: string | null,
): string {
  switch (reason) {
    case 'window_closed':
    case 'feedback_window_closed':
      return closesAt
        ? translate(locale, 'me.feedbackUi.unavailWindowClosedAt', {
            time: formatEventDateTime(closesAt),
          })
        : translate(locale, 'me.feedbackUi.unavailWindowClosed');
    case 'attendance_required_for_feedback':
      return translate(locale, 'me.feedbackUi.unavailAttendanceRequired');
    case 'event_not_ended':
      return translate(locale, 'me.feedbackUi.unavailEventNotEnded');
    case 'event_cancelled':
      return translate(locale, 'me.feedbackUi.unavailEventCancelled');
    case 'feedback_ineligible':
      return translate(locale, 'me.feedbackUi.unavailIneligible');
    default:
      return closesAt
        ? translate(locale, 'me.feedbackUi.unavailDefaultAt', {
            time: formatEventDateTime(closesAt),
          })
        : translate(locale, 'me.feedbackUi.unavailDefault');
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
  const { locale, t } = useI18n();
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
      setOverallRatingError(translate(getCurrentLocale(), 'me.feedbackUi.ratingRequired'));
      return;
    }
    if (overallComment.includes('\0')) {
      setOverallCommentError(translate(getCurrentLocale(), 'me.feedbackUi.commentInvalidChars'));
      return;
    }
    const trimmed = overallComment.trim();
    if (countChars(trimmed) > EVENT_FEEDBACK_COMMENT_MAX) {
      setOverallCommentError(
        translate(getCurrentLocale(), 'me.feedbackUi.eventCommentMaxError', {
          max: EVENT_FEEDBACK_COMMENT_MAX,
        }),
      );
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
        wasUpdate
          ? translate(getCurrentLocale(), 'me.feedbackUi.eventFeedbackUpdated')
          : translate(getCurrentLocale(), 'me.feedbackUi.eventFeedbackSubmitted'),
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
      patchSessionDraft(subId, {
        ratingError: translate(getCurrentLocale(), 'me.feedbackUi.ratingRequired'),
      });
      return;
    }
    if (draft.comment.includes('\0')) {
      patchSessionDraft(subId, {
        commentError: translate(getCurrentLocale(), 'me.feedbackUi.commentInvalidChars'),
      });
      return;
    }
    const trimmed = draft.comment.trim();
    if (countChars(trimmed) > SESSION_FEEDBACK_COMMENT_MAX) {
      patchSessionDraft(subId, {
        commentError: translate(getCurrentLocale(), 'me.feedbackUi.sessionCommentMaxError', {
          max: SESSION_FEEDBACK_COMMENT_MAX,
        }),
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
          ? translate(getCurrentLocale(), 'me.feedbackUi.sessionFeedbackUpdated')
          : translate(getCurrentLocale(), 'me.feedbackUi.sessionFeedbackSubmitted'),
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
        <LoadingState label={t('me.feedbackUi.loadingForm')} />
      </Card>
    );
  }

  if (loadError || !state) {
    return (
      <Card id="feedback">
        <Alert
          tone="destructive"
          title={t('me.feedbackUi.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadMyFeedback()}>
              {t('common.retry')}
            </Button>
          }
        >
          {loadError || t('me.feedbackUi.loadErrorFallback')}
        </Alert>
      </Card>
    );
  }

  const trimmedOverallCount = countChars(overallComment.trim());

  return (
    <Card id="feedback">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">{t('me.feedbackUi.panelTitle')}</h2>
          <p className="text-sm text-subtle m-0">
            {t('me.feedbackUi.panelSubtitle')}
          </p>
        </div>
        {state.can_submit ? (
          <Badge tone="outline" className="tabular-nums">
            {t('me.feedbackUi.deadlineBadge', { time: formatEventDateTime(state.closes_at) })}
          </Badge>
        ) : (
          <Badge tone="neutral">{t('me.feedbackUi.viewOnlyBadge')}</Badge>
        )}
      </div>

      {!state.can_submit ? (
        <Alert tone="info" className="mt-4">
          {formatUnavailableNotice(locale, state.unavailable_reason, state.closes_at)}
        </Alert>
      ) : null}

      <div className="mt-5">
        <h3 className="card-subtitle">{t('me.feedbackUi.overallSectionTitle')}</h3>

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
              legend={t('me.feedbackUi.overallLegend')}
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
              label={t('me.feedbackUi.overallCommentLabel')}
              rows={3}
              maxLength={EVENT_FEEDBACK_COMMENT_MAX}
              placeholder={t('me.feedbackUi.overallCommentPlaceholder')}
              value={overallComment}
              disabled={submittingEvent}
              error={overallCommentError ?? undefined}
              hint={t('me.feedbackUi.commentHint', {
                max: EVENT_FEEDBACK_COMMENT_MAX,
                count: trimmedOverallCount,
              })}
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
                {state.event_feedback
                  ? t('me.feedbackUi.updateFeedbackBtn')
                  : t('me.feedbackUi.submitFeedbackBtn')}
              </Button>
            </div>
          </form>
        ) : state.event_feedback ? (
          <div className="feedback-comment-card">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <Badge tone="ink" className="tabular-nums">
                <Star size={12} aria-hidden="true" />
                <span>
                  {t('me.feedbackUi.ratedBadge', { rating: state.event_feedback.overall_rating })}
                </span>
              </Badge>
              <span className="text-xs text-subtle tabular-nums">
                {t('me.feedbackUi.updatedAt', {
                  time: formatEventDateTime(state.event_feedback.updated_at),
                })}
              </span>
            </div>
            {state.event_feedback.comment ? (
              <p className="feedback-comment-text">{state.event_feedback.comment}</p>
            ) : (
              <p className="text-xs text-subtle m-0">{t('me.feedbackUi.noTextComment')}</p>
            )}
          </div>
        ) : (
          <p className="text-sm text-subtle m-0">
            {t('me.feedbackUi.noOverallSubmitted')}
          </p>
        )}
      </div>

      {sessions.length > 0 ? (
        <div className="mt-6 pt-2 border-top-hairline">
          <h3 className="card-subtitle mb-1">{t('me.feedbackUi.sessionsSectionTitle')}</h3>
          <p className="text-xs text-subtle m-0 mb-3">{t('me.feedbackUi.privacyNotice')}</p>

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
                        {t('me.feedbackUi.speakerPrefix', { name: item.speaker.name })}
                      </div>
                    </div>
                    {saved ? (
                      <Badge tone="ink" className="tabular-nums">
                        <Star size={12} aria-hidden="true" />
                        <span>
                          {t('me.feedbackUi.sessionRatedBadge', { rating: saved.rating })}
                        </span>
                      </Badge>
                    ) : null}
                  </div>

                  {isOwnSession ? (
                    <p className="text-xs text-subtle m-0">
                      {t('me.feedbackUi.ownSessionNote')}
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
                        legend={t('me.feedbackUi.sessionLegend', { title: item.topic_title })}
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
                        label={t('me.feedbackUi.sessionCommentLabel', { title: item.topic_title })}
                        rows={2}
                        maxLength={SESSION_FEEDBACK_COMMENT_MAX}
                        placeholder={t('me.feedbackUi.sessionCommentPlaceholder')}
                        value={draft.comment}
                        disabled={isSubmittingSession}
                        error={draft.commentError ?? undefined}
                        hint={t('me.feedbackUi.commentHint', {
                          max: SESSION_FEEDBACK_COMMENT_MAX,
                          count: trimmedSessionChars,
                        })}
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
                          {saved
                            ? t('me.feedbackUi.updateSessionBtn')
                            : t('me.feedbackUi.submitSessionBtn')}
                        </Button>
                      </div>
                    </form>
                  ) : saved ? (
                    <div className="flex flex-col gap-1">
                      {saved.comment ? (
                        <p className="feedback-comment-text">{saved.comment}</p>
                      ) : (
                        <p className="text-xs text-subtle m-0">{t('me.feedbackUi.noTextComment')}</p>
                      )}
                    </div>
                  ) : (
                    <p className="text-xs text-subtle m-0">
                      {t('me.feedbackUi.noSessionSubmitted')}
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
