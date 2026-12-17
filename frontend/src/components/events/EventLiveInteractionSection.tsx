import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import {
  Flame,
  Heart,
  HelpCircle,
  Lightbulb,
  MessageSquare,
  Pin,
  Sparkles,
  ThumbsUp,
  Users,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ContextHintBanner } from '../ui/ContextHintBanner';
import { TextareaField } from '../ui/FormFields';
import { LiveStatusBadge } from '../ui/LiveStatusBadge';
import { NativeSelect } from '../ui/NativeSelect';
import { useAuth } from '../../context/AuthContext';
import { useRealtime } from '../../context/RealtimeContext';
import { useEventStream } from '../../hooks/useEventStream';
import {
  createEventQuestion,
  getEventPresence,
  getEventReactions,
  heartbeatEventPresence,
  listEventQuestions,
  postEventReaction,
  toggleEventQuestionUpvote,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatReadableDateTime } from '../../lib/eventFormat';
import type { LiveFeatureAvailability } from '../../lib/eventLifecycle';
import { loginPath } from '../../lib/redirect';
import { LivePollsPanel } from './LivePollsPanel';
import type {
  EventPresenceSummaryView,
  EventQuestionView,
  EventReactionsSummaryView,
  PublicProgramItemView,
  ReactionKind,
} from '../../types/api';

const REACTION_META: Array<{ kind: ReactionKind; label: string; icon: typeof Sparkles }> = [
  { kind: 'applause', label: 'Applause', icon: Sparkles },
  { kind: 'insightful', label: 'Insightful', icon: Lightbulb },
  { kind: 'fire', label: 'Awesome', icon: Flame },
  { kind: 'heart', label: 'Love', icon: Heart },
  { kind: 'question', label: 'Curious', icon: HelpCircle },
];

export interface EventLiveInteractionSectionProps {
  eventId: string;
  /** From `liveFeatureAvailability`: organizer flags combined with the live window. */
  availability: LiveFeatureAvailability;
  qaRequireCheckIn: boolean;
  programItems?: PublicProgramItemView[];
  locationPathWithSearch: string;
}

/**
 * Live polls, Q&A and reactions. Each part follows its own availability: interactive during the
 * live window, read-only results after the event, absent otherwise. Nothing renders for a part
 * that has no content yet, except the live Q&A, which invites the first question.
 */
export function EventLiveInteractionSection({
  eventId,
  availability,
  qaRequireCheckIn,
  programItems = [],
  locationPathWithSearch,
}: EventLiveInteractionSectionProps) {
  const { user } = useAuth();
  const { status: sseStatus, isModuleEnabled } = useRealtime();
  const liveQaModuleEnabled = isModuleEnabled('realtime.live_qa');
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [isRenderedOnScreen, setIsRenderedOnScreen] = useState(true);

  const qaMode = availability.qa;
  const qaLive = qaMode === 'live';
  const engagementLive = availability.engagement;
  const anyLive = qaLive || engagementLive || availability.polls === 'live';

  const [questions, setQuestions] = useState<EventQuestionView[]>([]);
  const [qaLoading, setQaLoading] = useState(qaMode !== 'off');
  const [qaError, setQaError] = useState<string | null>(null);
  const [questionBody, setQuestionBody] = useState('');
  const [isAnonymous, setIsAnonymous] = useState(false);
  const [selectedSessionId, setSelectedSessionId] = useState('');
  const [submittingQuestion, setSubmittingQuestion] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [composerOpen, setComposerOpen] = useState(false);
  const [upvotingId, setUpvotingId] = useState<string | null>(null);

  const [reactions, setReactions] = useState<EventReactionsSummaryView | null>(null);
  const [reactingKind, setReactingKind] = useState<ReactionKind | null>(null);
  const [reactionError, setReactionError] = useState<string | null>(null);

  const [presence, setPresence] = useState<EventPresenceSummaryView | null>(null);
  const [isTyping, setIsTyping] = useState(false);
  const [pollsHaveContent, setPollsHaveContent] = useState(false);

  const loadSnapshot = useCallback(
    async (signal?: AbortSignal) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      try {
        const [qRes, rRes, pRes] = await Promise.all([
          qaMode !== 'off' ? listEventQuestions(eventId, { signal }).catch(() => null) : Promise.resolve(null),
          engagementLive ? getEventReactions(eventId, 60, signal).catch(() => null) : Promise.resolve(null),
          engagementLive ? getEventPresence(eventId, signal).catch(() => null) : Promise.resolve(null),
        ]);
        if (signal?.aborted) return;
        if (qRes && Array.isArray(qRes.data)) {
          setQuestions(qRes.data);
          setQaError(null);
        }
        if (rRes && Array.isArray(rRes.counts)) setReactions(rRes);
        if (pRes && typeof pRes.active_count === 'number') setPresence(pRes);
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'AbortError')) {
          setQaError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted) setQaLoading(false);
      }
    },
    [engagementLive, eventId, qaMode],
  );

  // Pause background polling/heartbeats cleanly whenever offscreen (`contentvisibilityautostatechange` + IntersectionObserver).
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const handleVisibilityState = (event: Event) => {
      const skipped = (event as Event & { skipped?: boolean }).skipped;
      if (typeof skipped === 'boolean') {
        setIsRenderedOnScreen(!skipped);
      }
    };
    el.addEventListener('contentvisibilityautostatechange', handleVisibilityState);

    let observer: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        (entries) => {
          const anyVisible = entries.some((entry) => entry.isIntersecting);
          setIsRenderedOnScreen(anyVisible);
        },
        { rootMargin: '150px' },
      );
      observer.observe(el);
    }

    return () => {
      el.removeEventListener('contentvisibilityautostatechange', handleVisibilityState);
      observer?.disconnect();
    };
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSnapshot(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadSnapshot]);

  const streamTopics = [
    ...(qaLive ? [`event:${eventId}:qa`] : []),
    ...(engagementLive ? [`event:${eventId}:live`] : []),
  ];
  useEventStream({
    module: 'realtime.live_qa',
    topics: streamTopics,
    enabled: Boolean(eventId) && streamTopics.length > 0,
    onEvent: () => {
      void loadSnapshot();
    },
    onResync: () => {
      void loadSnapshot();
    },
  });

  useEffect(() => {
    if (!isRenderedOnScreen || !(qaLive || engagementLive)) return;
    const intervalId = window.setInterval(() => {
      if (document.visibilityState === 'hidden') return;
      if (liveQaModuleEnabled && sseStatus !== 'live') {
        void loadSnapshot();
      }
      if (user && engagementLive) {
        void heartbeatEventPresence(eventId, { surface: 'qa', is_typing: isTyping })
          .then(setPresence)
          .catch(() => undefined);
      }
    }, 20_000);
    return () => window.clearInterval(intervalId);
  }, [
    engagementLive,
    eventId,
    isRenderedOnScreen,
    isTyping,
    liveQaModuleEnabled,
    loadSnapshot,
    qaLive,
    sseStatus,
    user,
  ]);

  useEffect(() => {
    if (!user || !isTyping || !isRenderedOnScreen || !engagementLive) return;
    const timer = window.setTimeout(() => {
      void heartbeatEventPresence(eventId, { surface: 'qa', is_typing: true })
        .then(setPresence)
        .catch(() => undefined);
    }, 450);
    return () => window.clearTimeout(timer);
  }, [engagementLive, eventId, isRenderedOnScreen, isTyping, user]);

  const handleSubmitQuestion = async (e: FormEvent) => {
    e.preventDefault();
    if (!user || !qaLive || submittingQuestion) return;
    const clean = questionBody.trim();
    if (clean.length < 5) {
      setSubmitError('Question must be at least 5 characters.');
      return;
    }
    setSubmittingQuestion(true);
    setSubmitError(null);
    try {
      const created = await createEventQuestion(eventId, {
        body: clean,
        is_anonymous: isAnonymous,
        submission_id: selectedSessionId || null,
      });
      setQuestions((prev) => [created, ...prev]);
      setQuestionBody('');
      setIsAnonymous(false);
      setIsTyping(false);
      setComposerOpen(false);
    } catch (err) {
      setSubmitError(getFriendlyErrorMessage(err));
    } finally {
      setSubmittingQuestion(false);
    }
  };

  const handleUpvote = async (questionId: string) => {
    if (!user || !qaLive || upvotingId) return;
    setUpvotingId(questionId);
    try {
      const updated = await toggleEventQuestionUpvote(eventId, questionId);
      setQuestions((prev) =>
        prev.map((q) =>
          q.id === updated.id
            ? { ...q, upvote_count: updated.upvote_count, viewer_has_upvoted: updated.viewer_has_upvoted }
            : q,
        ),
      );
    } catch (err) {
      setQaError(getFriendlyErrorMessage(err));
    } finally {
      setUpvotingId(null);
    }
  };

  const handleReaction = async (kind: ReactionKind) => {
    if (!user || reactingKind || !engagementLive) return;
    setReactingKind(kind);
    setReactionError(null);
    try {
      const summary = await postEventReaction(eventId, kind);
      setReactions(summary);
    } catch (err) {
      setReactionError(getFriendlyErrorMessage(err));
    } finally {
      setReactingKind(null);
    }
  };

  const reactionCountsMap = new Map(
    (reactions?.counts ?? []).map((item) => [item.reaction_kind, item.count]),
  );
  // An archive shows only what happened: no heading for an event without questions.
  const showQaSection = qaLive || (qaMode === 'archive' && (Boolean(qaError) || questions.length > 0));
  const activeCount = presence?.active_count ?? 0;
  const typingCount = presence?.typing_count ?? 0;
  const showsSomething = showQaSection || engagementLive || (availability.polls !== 'off' && pollsHaveContent);

  return (
    <div
      ref={containerRef}
      className="event-detail-stack"
      data-slot="event-live-interaction"
      data-live={anyLive ? 'true' : 'false'}
      data-empty={showsSomething ? undefined : 'true'}
    >
      {availability.polls !== 'off' ? (
        <LivePollsPanel
          eventId={eventId}
          mode={availability.polls}
          loginHref={loginPath(locationPathWithSearch)}
          externalVisible={isRenderedOnScreen}
          onContentChange={setPollsHaveContent}
        />
      ) : null}

      {showQaSection ? (
        <section aria-labelledby="event-qa-heading" data-slot="event-qa">
          <div className="ui-mb-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
            <h2 id="event-qa-heading" className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-lg font-semibold tracking-heading text-text-strong">
              <MessageSquare className="size-5" aria-hidden="true" />
              {qaLive ? 'Live Q&A' : 'Event Q&A'}
              {qaLive ? <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} /> : null}
            </h2>
            {qaLive && qaRequireCheckIn ? <Badge tone="outline">Check-in required to post</Badge> : null}
          </div>

          {qaLive ? (
            <ContextHintBanner
              hintKey="qa.first_visit_hint"
              title="Tip: Ask concise questions & upvote helpful ones"
              description="Questions can target the general event or a specific speaker session. Upvote existing questions to bring them to the speakers' attention."
            />
          ) : null}

          {qaError ? (
            <Alert tone="destructive" className="mt-3">
              {qaError}
            </Alert>
          ) : null}

          {qaLive ? (
            user ? (
              composerOpen ? (
                <Card className="mt-4">
                  <form className="form-stack" onSubmit={handleSubmitQuestion} noValidate>
                    {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

                    <TextareaField
                      id="qa-question-body"
                      label="Ask the speakers or organizers"
                      rows={3}
                      maxLength={1000}
                      required
                      placeholder="Write a clear question for this session or panel (5–1,000 characters)..."
                      value={questionBody}
                      onChange={(e) => {
                        const val = e.target.value;
                        setQuestionBody(val);
                        setIsTyping(val.trim().length > 0);
                      }}
                    />

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-4">
                        {programItems.length > 0 ? (
                          <label className="ui-flex ui-items-center ui-gap-2 text-sm text-text-default">
                            <span className="sr-only">Session</span>
                            <NativeSelect
                              aria-label="Target session (optional)"
                              value={selectedSessionId}
                              onChange={(e) => setSelectedSessionId(e.target.value)}
                            >
                              <option value="">General event Q&amp;A</option>
                              {programItems.map((item) => (
                                <option key={item.submission_id} value={item.submission_id}>
                                  Session: {item.topic_title}
                                </option>
                              ))}
                            </NativeSelect>
                          </label>
                        ) : null}

                        <label className="ui-flex ui-items-center ui-gap-2 text-sm text-text-default">
                          <input
                            type="checkbox"
                            checked={isAnonymous}
                            onChange={(e) => setIsAnonymous(e.target.checked)}
                          />
                          <span>Post anonymously</span>
                        </label>
                      </div>

                      <div className="ui-flex ui-items-center ui-gap-2">
                        <Button
                          type="button"
                          variant="secondary"
                          onClick={() => {
                            setComposerOpen(false);
                            setIsTyping(false);
                          }}
                        >
                          Cancel
                        </Button>
                        <Button type="submit" loading={submittingQuestion}>
                          Submit question
                        </Button>
                      </div>
                    </div>
                  </form>
                </Card>
              ) : (
                <div className="mt-4">
                  <Button type="button" variant="outline" size="sm" onClick={() => setComposerOpen(true)}>
                    <MessageSquare className="size-ext-16" aria-hidden="true" />
                    Ask a question
                  </Button>
                </div>
              )
            ) : (
              <p className="ui-m-0 mt-4 text-sm text-text-muted">
                <Link to={loginPath(locationPathWithSearch)} className="font-medium text-text-strong underline underline-offset-4">
                  Sign in
                </Link>{' '}
                to ask a question or upvote one.
              </p>
            )
          ) : null}

          <div className="mt-4 ui-flex ui-flex-col ui-gap-3">
            {qaLoading ? (
              <div className="h-24 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
            ) : questions.length === 0 ? (
              <p className="ui-m-0 text-sm text-text-muted">No questions yet.</p>
            ) : (
              <ul className="ui-m-0 list-none divide-y divide-border-hairline border-0 border-y border-solid border-border-hairline p-0" data-slot="qa-list">
                {questions.map((q) => (
                  <li key={q.id} className="ui-flex ui-items-start ui-justify-between ui-gap-3 py-4">
                    <div className="min-w-0 flex-1">
                      {q.is_pinned || q.status === 'answered' || q.session ? (
                        <div className="ui-mb-2 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                          {q.is_pinned ? (
                            <Badge tone="ink">
                              <Pin size={12} aria-hidden="true" />
                              Pinned
                            </Badge>
                          ) : null}
                          {q.status === 'answered' ? <Badge tone="neutral">Answered</Badge> : null}
                          {q.session ? <Badge tone="outline">{q.session.title}</Badge> : null}
                        </div>
                      ) : null}
                      <p className="ui-m-0 whitespace-pre-wrap break-words text-text-strong">{q.body}</p>
                      <p className="ui-m-0 mt-2 text-xs text-text-subtle">
                        {q.is_anonymous && !q.is_author ? 'Anonymous' : q.author.name} · {formatReadableDateTime(q.created_at)}
                      </p>
                    </div>
                    {qaLive ? (
                      <Button
                        type="button"
                        size="sm"
                        variant={q.viewer_has_upvoted ? 'primary' : 'outline'}
                        disabled={!user || upvotingId === q.id}
                        aria-pressed={q.viewer_has_upvoted}
                        aria-label={`Upvote question (${q.upvote_count} ${q.upvote_count === 1 ? 'vote' : 'votes'})`}
                        onClick={() => void handleUpvote(q.id)}
                      >
                        <ThumbsUp className="size-ext-16" aria-hidden="true" />
                        <span className="tabular-nums">{q.upvote_count}</span>
                      </Button>
                    ) : q.upvote_count > 0 ? (
                      <span className="ui-inline-flex ui-items-center ui-gap-1 text-sm text-text-muted tabular-nums">
                        <ThumbsUp className="size-ext-16" aria-hidden="true" />
                        <span className="sr-only">Upvotes: </span>
                        {q.upvote_count}
                      </span>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </section>
      ) : null}

      {engagementLive ? (
        <section aria-labelledby="event-live-engagement-heading" data-slot="live-engagement">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
            <div className="ui-flex ui-flex-col ui-gap-1">
              <h2 id="event-live-engagement-heading" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
                Live engagement
              </h2>
              {activeCount > 0 ? (
                <p className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-sm text-text-muted">
                  <Users className="size-ext-16 shrink-0" aria-hidden="true" />
                  <span>
                    {activeCount} {activeCount === 1 ? 'person' : 'people'} here now
                    {typingCount > 0 ? ` · ${typingCount} typing a question` : ''}
                  </span>
                </p>
              ) : null}
            </div>
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2" role="group" aria-label="Live event reactions">
              {REACTION_META.map(({ kind, label, icon: Icon }) => {
                const count = reactionCountsMap.get(kind) ?? 0;
                return (
                  <Button
                    key={kind}
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={!user || reactingKind !== null}
                    onClick={() => void handleReaction(kind)}
                    aria-label={count > 0 ? `${label} reaction (${count})` : `${label} reaction`}
                  >
                    <Icon className="size-ext-16" aria-hidden="true" />
                    <span>{label}</span>
                    {count > 0 ? <span className="text-xs tabular-nums">{count}</span> : null}
                  </Button>
                );
              })}
            </div>
          </div>
          {!user ? (
            <p className="ui-m-0 mt-2 text-xs text-text-subtle">
              <Link to={loginPath(locationPathWithSearch)} className="underline">
                Sign in
              </Link>{' '}
              to send live reactions.
            </p>
          ) : null}
          {reactionError ? (
            <Alert tone="destructive" className="mt-3">
              {reactionError}
            </Alert>
          ) : null}
        </section>
      ) : null}
    </div>
  );
}
