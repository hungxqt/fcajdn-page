import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Star } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { Alert } from '../ui/Alert';
import { RemoteUpdateNotice } from '../ui/RemoteUpdateNotice';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextareaField } from '../ui/FormFields';
import { StarRatingInput } from './StarRatingInput';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatReadableDateTime } from '../../lib/eventFormat';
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
  'Comments on each session are sent anonymously to the speaker and are visible to organizers.';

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
        ? `The deadline to submit and edit feedback passed at ${formatReadableDateTime(closesAt)}. You can still review the feedback you submitted.`
        : 'The deadline to submit and edit feedback has passed. You can still review the feedback you submitted.';
    case 'attendance_required_for_feedback':
      return 'This event requires check-in to submit feedback.';
    case 'event_not_ended':
      return 'Feedback opens as soon as the event ends.';
    case 'event_cancelled':
      return 'This event was canceled, so feedback is not accepted.';
    case 'feedback_ineligible':
      return 'Only attendees with a confirmed spot can submit feedback for this event.';
    default:
      return closesAt
        ? `Feedback submission and editing is closed (deadline: ${formatReadableDateTime(closesAt)}).`
        : 'You cannot submit or edit feedback for this event right now.';
  }
}

export interface EventFeedbackPanelProps {
  eventId: string;
  programItems?: PublicProgramItemView[] | null;
  currentUserId?: string | null;
  onReady?: () => void;
}

export function EventFeedbackPanel({
  eventId,
  programItems,
  currentUserId,
  onReady,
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
  const stateRef = useRef(state);
  useEffect(() => {
    stateRef.current = state;
  }, [state]);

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
    async (signal?: AbortSignal, silent = false) => {
      const reqId = ++reqSeqRef.current;
      const skipSpinner = silent && stateRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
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
        if (!skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current && !skipSpinner) {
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

  const loadProgramSessions = useCallback(
    async (signal?: AbortSignal) => {
      if (programItems !== undefined) return;
      try {
        const res = await apiFetch<ListResponse<PublicProgramItemView>>(
          `/api/v1/events/${encodeURIComponent(eventId)}/program`,
          {
            query: { page: 1, page_size: 100 },
            signal,
          },
        );
        if (!signal?.aborted) {
          setFetchedSessions(res.data);
        }
      } catch {
        // Best-effort fallback when programItems prop is omitted.
      }
    },
    [eventId, programItems],
  );

  useEffect(() => {
    if (programItems !== undefined) return;
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadProgramSessions(controller.signal);
      }
    });
    return () => controller.abort();
  }, [programItems, loadProgramSessions]);

  const isFeedbackDirty = useMemo(() => {
    const baseOverallRating = state?.event_feedback?.overall_rating ?? null;
    const baseOverallComment = state?.event_feedback?.comment ?? '';
    if (overallRating !== baseOverallRating || overallComment !== baseOverallComment) {
      return true;
    }
    return Object.entries(sessionDrafts).some(([subId, draft]) => {
      const serverFb = state?.session_feedbacks?.[subId];
      return (
        draft.rating !== (serverFb?.rating ?? null) ||
        draft.comment !== (serverFb?.comment ?? '')
      );
    });
  }, [overallComment, overallRating, sessionDrafts, state]);

  const {
    hasRemoteUpdate: hasRemoteFeedbackUpdate,
    dismiss: dismissRemoteFeedbackUpdate,
    syncNow: syncLatestFeedback,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:detail`, `event:${eventId}:feedback`],
    enabled: Boolean(eventId),
    isDirty: isFeedbackDirty,
    onCleanUpdate: () => void loadMyFeedback(undefined, true),
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:schedule`],
    enabled: Boolean(eventId) && programItems === undefined,
    onEvent: () => void loadProgramSessions(),
    onResync: () => void loadProgramSessions(),
  });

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
      setOverallRatingError('Select a rating from 1 to 5 stars.');
      return;
    }
    if (overallComment.includes('\0')) {
      setOverallCommentError('Comment contains invalid characters.');
      return;
    }
    const trimmed = overallComment.trim();
    if (countChars(trimmed) > EVENT_FEEDBACK_COMMENT_MAX) {
      setOverallCommentError(`Event comment must be no more than ${EVENT_FEEDBACK_COMMENT_MAX} characters.`);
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
        wasUpdate ? 'Your event feedback was updated.' : 'Thank you for submitting your event feedback.',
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
      patchSessionDraft(subId, { ratingError: 'Select a rating from 1 to 5 stars.' });
      return;
    }
    if (draft.comment.includes('\0')) {
      patchSessionDraft(subId, { commentError: 'Comment contains invalid characters.' });
      return;
    }
    const trimmed = draft.comment.trim();
    if (countChars(trimmed) > SESSION_FEEDBACK_COMMENT_MAX) {
      patchSessionDraft(subId, {
        commentError: `Session comment must be no more than ${SESSION_FEEDBACK_COMMENT_MAX} characters.`,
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
          ? 'Session feedback updated.'
          : 'Session feedback submitted.',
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

  useEffect(() => {
    if (!loading || state) onReady?.();
  }, [loading, state, onReady]);

  if (loading && !state) {
    return (
      <Card>
        <LoadingState label="Loading feedback form…" />
      </Card>
    );
  }

  if (loadError || !state) {
    return (
      <Card>
        <Alert
          tone="destructive"
          title="Could not load feedback"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadMyFeedback()}>
              Try again
            </Button>
          }
        >
          {loadError || 'Could not load the event feedback status.'}
        </Alert>
      </Card>
    );
  }

  const trimmedOverallCount = countChars(overallComment.trim());

  return (
    <Card>
      <RemoteUpdateNotice
        visible={hasRemoteFeedbackUpdate}
        className="mb-4"
        onSyncLatest={() => syncLatestFeedback(() => loadMyFeedback(undefined, true))}
        onDismiss={dismissRemoteFeedbackUpdate}
      />
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">Event &amp; session feedback</h2>
          <p className="text-sm text-subtle m-0">
            Share your feedback to help organizers and speakers improve future
            sessions.
          </p>
        </div>
        {state.can_submit ? (
          <Badge tone="outline" className="tabular-nums">
            Feedback deadline: {formatReadableDateTime(state.closes_at)}
          </Badge>
        ) : (
          <Badge tone="neutral">View only</Badge>
        )}
      </div>

      {!state.can_submit ? (
        <Alert tone="info" className="mt-4">
          {formatUnavailableNotice(state.unavailable_reason, state.closes_at)}
        </Alert>
      ) : null}

      <div className="mt-5">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="card-subtitle m-0">Overall event feedback</h3>
          <Badge tone={state.event_feedback ? 'ink' : 'outline'}>
            {state.event_feedback ? 'Submitted' : 'Not submitted'}
          </Badge>
        </div>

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
              legend="Overall satisfaction with the event"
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
              label="Event comment (optional)"
              rows={3}
              maxLength={EVENT_FEEDBACK_COMMENT_MAX}
              placeholder="Organization, agenda content, networking space…"
              value={overallComment}
              disabled={submittingEvent}
              error={overallCommentError ?? undefined}
              hint={`Optional · no more than ${EVENT_FEEDBACK_COMMENT_MAX} characters (${trimmedOverallCount}/${EVENT_FEEDBACK_COMMENT_MAX}).`}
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
                {state.event_feedback ? 'Update feedback' : 'Submit feedback'}
              </Button>
            </div>
          </form>
        ) : state.event_feedback ? (
          <div className="feedback-comment-card">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <Badge tone="ink" className="tabular-nums">
                <Star size={12} aria-hidden="true" />
                <span>Rated: {state.event_feedback.overall_rating}/5 stars</span>
              </Badge>
              <span className="text-xs text-subtle tabular-nums">
                Updated at {formatReadableDateTime(state.event_feedback.updated_at)}
              </span>
            </div>
            {state.event_feedback.comment ? (
              <p className="feedback-comment-text">{state.event_feedback.comment}</p>
            ) : (
              <p className="text-xs text-subtle m-0">No written comment.</p>
            )}
          </div>
        ) : (
          <p className="text-sm text-subtle m-0">
            You have not submitted overall feedback for this event.
          </p>
        )}
      </div>

      {sessions.length > 0 ? (
        <div className="mt-6 pt-2 border-top-hairline">
          <h3 className="card-subtitle mb-1">Session feedback</h3>
          <p className="text-xs text-subtle m-0 mb-3">{SESSION_FEEDBACK_PRIVACY_NOTICE}</p>

          <div className="flex flex-col gap-3">
            {sessions.map((item) => {
              const isOwnSession = Boolean(
                currentUserId &&
                  (item.speaker.id === currentUserId ||
                    (item.co_speakers ?? []).some((cs) => cs.id === currentUserId)),
              );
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
                        Speaker: {item.speaker.name}
                        {item.co_speakers?.length
                          ? ` · Co-speaker${item.co_speakers.length > 1 ? 's' : ''}: ${item.co_speakers.map((cs) => cs.name).join(', ')}`
                          : ''}
                      </div>
                    </div>
                    {saved ? (
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                        <Badge tone="ink">Submitted</Badge>
                        <Badge tone="ink" className="tabular-nums">
                          <Star size={12} aria-hidden="true" />
                          <span>Rated {saved.rating}/5 stars</span>
                        </Badge>
                      </div>
                    ) : isOwnSession ? (
                      <Badge tone="outline">Your session</Badge>
                    ) : (
                      <Badge tone="outline">Not submitted</Badge>
                    )}
                  </div>

                  {isOwnSession ? (
                    <p className="text-xs text-subtle m-0">
                      You are the speaker for this session, so you cannot rate it.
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
                        legend={`Session rating: ${item.topic_title}`}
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
                        label={`Comment on session "${item.topic_title}" (optional)`}
                        rows={2}
                        maxLength={SESSION_FEEDBACK_COMMENT_MAX}
                        placeholder="Helpful points or constructive suggestions for the speaker…"
                        value={draft.comment}
                        disabled={isSubmittingSession}
                        error={draft.commentError ?? undefined}
                        hint={`Optional · no more than ${SESSION_FEEDBACK_COMMENT_MAX} characters (${trimmedSessionChars}/${SESSION_FEEDBACK_COMMENT_MAX}).`}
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
                          {saved ? 'Update session rating' : 'Submit session rating'}
                        </Button>
                      </div>
                    </form>
                  ) : saved ? (
                    <div className="flex flex-col gap-1">
                      {saved.comment ? (
                        <p className="feedback-comment-text">{saved.comment}</p>
                      ) : (
                        <p className="text-xs text-subtle m-0">No written comment.</p>
                      )}
                    </div>
                  ) : (
                    <p className="text-xs text-subtle m-0">
                      No feedback submitted for this session yet.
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
