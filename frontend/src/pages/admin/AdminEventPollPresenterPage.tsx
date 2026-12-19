import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  EyeOff,
  Maximize2,
  Minimize2,
  Play,
  RefreshCw,
  Square,
  Users,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import { EventQrCode } from '../../components/events/EventQrCode';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { LiveStatusBadge } from '../../components/ui/LiveStatusBadge';
import { useAuth } from '../../context/AuthContext';
import { usePresenterFullscreen } from '../../hooks/usePresenterFullscreen';
import { eventQrLink, type EventQrMode } from '../../lib/eventQr';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  closeAdminEventPoll,
  fetchAdminEventPolls,
  openAdminEventPoll,
  revealAdminQuizPoll,
} from '../../lib/livePollsApi';
import { useConditionalPoll } from '../../lib/polling';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AdminEventPollView, AdminEventPollsOverviewView } from '../../types/generated';

export function AdminEventPollPresenterPage() {
  const { eventId = '' } = useParams<{ eventId: string }>();
  const [searchParams, setSearchParams] = useSearchParams();
  const { isAdmin } = useAuth();
  const [qrMode, setQrMode] = useState<EventQrMode>('poll');
  const { isFullscreen, fullscreenError, toggleFullscreen } = usePresenterFullscreen();
  const [busyAction, setBusyAction] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [liveAnnouncement, setLiveAnnouncement] = useState('');

  const fetcher = useCallback(
    ({ etag, signal }: { etag: string | null; signal: AbortSignal }) =>
      fetchAdminEventPolls(eventId, { etag, signal }),
    [eventId],
  );

  const getIntervalMs = useCallback(() => 3_000, []);

  const realtimeConfig = useMemo(
    () => ({
      module: 'realtime.live_qa' as const,
      topics: [`event:${eventId}:polls`],
      fallbackOnlyWhenRealtimeEnabled: false,
    }),
    [eventId],
  );

  const { data, loading, error, isReconnecting, refresh } =
    useConditionalPoll<AdminEventPollsOverviewView>({
      enabled: Boolean(eventId),
      fetcher,
      getIntervalMs,
      jitterMs: 250,
      resetKey: eventId,
      realtime: realtimeConfig,
    });

  useDocumentTitle(
    data ? `${data.event_title} — Live Polls Stage` : 'Live Polls Presenter',
  );

  const nonArchivedPolls = (data?.polls ?? []).filter((p) => p.status !== 'archived');
  const requestedPollId = searchParams.get('pollId');
  const activeIndex = (() => {
    if (nonArchivedPolls.length === 0) return -1;
    if (requestedPollId) {
      const found = nonArchivedPolls.findIndex((p) => p.id === requestedPollId);
      if (found >= 0) return found;
    }
    const openIdx = nonArchivedPolls.findIndex((p) => p.status === 'open');
    return openIdx >= 0 ? openIdx : 0;
  })();

  const activePoll: AdminEventPollView | null =
    activeIndex >= 0 ? nonArchivedPolls[activeIndex] : null;

  const selectPollByIndex = useCallback(
    (index: number) => {
      if (nonArchivedPolls.length === 0) return;
      const wrapped =
        ((index % nonArchivedPolls.length) + nonArchivedPolls.length) %
        nonArchivedPolls.length;
      const next = nonArchivedPolls[wrapped];
      setSearchParams({ pollId: next.id }, { replace: true });
      setLiveAnnouncement(`Showing poll: ${next.question}`);
    },
    [nonArchivedPolls, setSearchParams],
  );

  const handleStageAction = useCallback(
    async (action: () => Promise<AdminEventPollView>, announcement: string) => {
      if (!activePoll || busyAction) return;
      setBusyAction(true);
      setActionError(null);
      try {
        await action();
        setLiveAnnouncement(announcement);
        await refresh();
      } catch (err) {
        setActionError(getFriendlyErrorMessage(err));
      } finally {
        setBusyAction(false);
      }
    },
    [activePoll, busyAction, refresh],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (document.querySelector('dialog[open]')) return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)
      ) {
        return;
      }

      if (event.key === 'f' || event.key === 'F') {
        event.preventDefault();
        void toggleFullscreen();
      } else if (event.key === 'ArrowRight') {
        event.preventDefault();
        if (activeIndex >= 0) selectPollByIndex(activeIndex + 1);
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        if (activeIndex >= 0) selectPollByIndex(activeIndex - 1);
      } else if ((event.key === 'c' || event.key === 'C') && activePoll?.status === 'open') {
        event.preventDefault();
        void handleStageAction(
          () => closeAdminEventPoll(eventId, activePoll.id),
          `Closed poll: ${activePoll.question}`,
        );
      } else if (
        (event.key === 'r' || event.key === 'R') &&
        activePoll &&
        activePoll.poll_kind === 'quiz' &&
        !activePoll.answer_revealed_at &&
        (activePoll.status === 'open' || activePoll.status === 'closed')
      ) {
        event.preventDefault();
        void handleStageAction(
          () => revealAdminQuizPoll(eventId, activePoll.id),
          `Correct answer revealed for: ${activePoll.question}`,
        );
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activeIndex,
    activePoll,
    eventId,
    handleStageAction,
    toggleFullscreen,
    selectPollByIndex,
  ]);

  const exitHref = isAdmin
    ? `/admin/events/${encodeURIComponent(eventId)}?tab=live`
    : '/me/staff-events';

  const qrLink = eventQrLink(eventId, qrMode);

  if (loading && !data) {
    return (
      <div className="theme-stage poll-presenter-root ui-items-center justify-center p-6">
        <LoadingState label="Preparing live polls projector…" />
      </div>
    );
  }

  if (error && !data) {
    return (
      <div className="theme-stage poll-presenter-root ui-items-center justify-center gap-4 p-6">
        <Alert tone="destructive">{error}</Alert>
        <Button asChild variant="outline">
          <Link to={exitHref}>Exit presentation</Link>
        </Button>
      </div>
    );
  }

  const maxVotes = Math.max(activePoll?.total_voters ?? 0, 1);

  return (
    <div className="theme-stage poll-presenter-root" data-slot="poll-presenter-page">
      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {liveAnnouncement}
      </div>

      <header className="poll-presenter-header">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
          <Button asChild size="sm" variant="outline">
            <Link to={exitHref}>Exit</Link>
          </Button>
          <div>
            <div className="ui-flex ui-items-center ui-gap-2 text-xs uppercase tracking-wider text-text-subtle">
              <span>Live Polls Stage</span>
              <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} />
            </div>
            <div className="text-base font-semibold text-text-inverse">
              {data?.event_title ?? 'Event'}
            </div>
          </div>
          {isReconnecting ? (
            <Badge tone="outline">Reconnecting…</Badge>
          ) : null}
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          {nonArchivedPolls.length > 1 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="outline"
                aria-label="Previous poll"
                onClick={() => selectPollByIndex(activeIndex - 1)}
              >
                <ArrowLeft className="size-4" aria-hidden="true" />
                Prev
              </Button>
              <span className="px-2 text-xs font-medium tabular-nums text-text-inverse">
                {activeIndex + 1} / {nonArchivedPolls.length}
              </span>
              <Button
                type="button"
                size="sm"
                variant="outline"
                aria-label="Next poll"
                onClick={() => selectPollByIndex(activeIndex + 1)}
              >
                Next
                <ArrowRight className="size-4" aria-hidden="true" />
              </Button>
            </>
          ) : null}

          <Button type="button" size="sm" variant="outline" onClick={() => void refresh()}>
            <RefreshCw className="size-4" aria-hidden="true" />
            Refresh
          </Button>

          <Button
            type="button"
            size="sm"
            variant="outline"
            onClick={() => void toggleFullscreen()}
          >
            {isFullscreen ? (
              <>
                <Minimize2 className="size-4" aria-hidden="true" /> Exit full screen
              </>
            ) : (
              <>
                <Maximize2 className="size-4" aria-hidden="true" /> Full screen (F)
              </>
            )}
          </Button>
        </div>
      </header>

      {actionError || fullscreenError ? (
        <div className="px-6 pt-4">
          <Alert tone="destructive">{actionError ?? fullscreenError}</Alert>
        </div>
      ) : null}

      <div className="poll-presenter-main">
        <section className="ui-flex ui-flex-col ui-gap-5" aria-label="Active live poll">
          {!activePoll ? (
            <EmptyState
              title="No active polls to project"
              description="Create or open a poll in Organizer Live Ops to display results on the big screen."
            />
          ) : (
            <>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                <div className="poll-meta-row">
                  <Badge tone={activePoll.status === 'open' ? 'ink' : 'outline'}>
                    {activePoll.status === 'open'
                      ? 'Open for voting'
                      : activePoll.status === 'closed'
                        ? 'Voting closed'
                        : 'Draft'}
                  </Badge>
                  {activePoll.poll_kind === 'quiz' ? (
                    <Badge tone="outline">Mini-quiz</Badge>
                  ) : null}
                  {activePoll.is_anonymous ? (
                    <Badge tone="outline">
                      <EyeOff className="size-3.5" aria-hidden="true" /> Anonymous
                    </Badge>
                  ) : null}
                  {activePoll.session_title ? (
                    <Badge tone="outline">Talk: {activePoll.session_title}</Badge>
                  ) : null}
                </div>

                <div className="ui-flex ui-items-center ui-gap-2 text-lg font-semibold tabular-nums text-text-inverse">
                  <Users className="size-5" aria-hidden="true" />
                  <span>{activePoll.total_voters} votes</span>
                  <span className="text-sm text-text-subtle">
                    ({activePoll.participation_rate_pct.toFixed(1)}%)
                  </span>
                </div>
              </div>

              <h1 className="poll-presenter-question">{activePoll.question}</h1>
              {activePoll.description ? (
                <p className="ui-m-0 text-base text-text-subtle">{activePoll.description}</p>
              ) : null}

              <div className="ui-flex ui-flex-col ui-gap-3">
                {activePoll.options.map((opt) => {
                  const revealedCorrect =
                    activePoll.poll_kind === 'quiz' &&
                    Boolean(activePoll.answer_revealed_at) &&
                    opt.is_correct;
                  return (
                    <div
                      key={opt.id}
                      className={`poll-presenter-option ${revealedCorrect ? 'is-correct' : ''}`}
                    >
                      <div className="poll-option-result-head">
                        <div className="ui-flex ui-items-center ui-gap-2">
                          <span className="poll-presenter-option-label">{opt.label}</span>
                          {revealedCorrect ? (
                            <Badge tone="neutral">
                              <CheckCircle2 className="size-4" aria-hidden="true" />
                              Correct answer
                            </Badge>
                          ) : null}
                        </div>
                        <span className="poll-option-stats text-lg font-bold text-text-inverse">
                          {opt.vote_count} ({opt.vote_pct.toFixed(0)}%)
                        </span>
                      </div>
                      <progress
                        className="poll-presenter-progress"
                        value={opt.vote_count}
                        max={maxVotes}
                        aria-label={`${opt.label}: ${opt.vote_pct.toFixed(0)}%`}
                      />
                    </div>
                  );
                })}
              </div>

              {activePoll.poll_kind === 'quiz' && activePoll.answer_revealed_at ? (
                <div className="rounded-md border border-solid border-status-success-border p-4">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                    <strong className="ui-flex ui-items-center ui-gap-2 text-base text-text-inverse">
                      <CheckCircle2 className="size-5" aria-hidden="true" />
                      Answer revealed
                    </strong>
                    {activePoll.quiz_accuracy_pct !== null ? (
                      <span className="text-sm font-semibold tabular-nums text-text-inverse">
                        {activePoll.quiz_correct_voters ?? 0} / {activePoll.total_voters} correct (
                        {activePoll.quiz_accuracy_pct.toFixed(1)}%)
                      </span>
                    ) : null}
                  </div>
                  {activePoll.explanation ? (
                    <p className="ui-m-0 ui-mt-2 text-sm text-text-inverse">
                      {activePoll.explanation}
                    </p>
                  ) : null}
                </div>
              ) : null}

              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 pt-2">
                {(activePoll.status === 'draft' || activePoll.status === 'closed') &&
                !activePoll.answer_revealed_at ? (
                  <Button
                    type="button"
                    size="md"
                    variant="primary"
                    loading={busyAction}
                    onClick={() =>
                      void handleStageAction(
                        () => openAdminEventPoll(eventId, activePoll.id),
                        `Opened poll: ${activePoll.question}`,
                      )
                    }
                  >
                    <Play className="size-4" aria-hidden="true" />
                    Open poll
                  </Button>
                ) : null}

                {activePoll.status === 'open' ? (
                  <Button
                    type="button"
                    size="md"
                    variant="secondary"
                    loading={busyAction}
                    onClick={() =>
                      void handleStageAction(
                        () => closeAdminEventPoll(eventId, activePoll.id),
                        `Closed poll: ${activePoll.question}`,
                      )
                    }
                  >
                    <Square className="size-4" aria-hidden="true" />
                    Close poll (C)
                  </Button>
                ) : null}

                {activePoll.poll_kind === 'quiz' &&
                !activePoll.answer_revealed_at &&
                (activePoll.status === 'open' || activePoll.status === 'closed') ? (
                  <Button
                    type="button"
                    size="md"
                    variant="outline"
                    loading={busyAction}
                    onClick={() =>
                      void handleStageAction(
                        () => revealAdminQuizPoll(eventId, activePoll.id),
                        `Correct answer revealed for: ${activePoll.question}`,
                      )
                    }
                  >
                    <CheckCircle2 className="size-4" aria-hidden="true" />
                    Reveal answer (R)
                  </Button>
                ) : null}
              </div>
            </>
          )}
        </section>

        <aside className="poll-presenter-qr-box min-w-0" aria-label="Audience QR code">
          <div role="group" aria-label="QR destination" className="ui-flex ui-flex-wrap justify-center ui-gap-2">
            <Button
              type="button"
              size="sm"
              variant={qrMode === 'poll' ? 'primary' : 'outline'}
              className="ui-touch-target"
              aria-pressed={qrMode === 'poll'}
              onClick={() => setQrMode('poll')}
            >
              <Check className={`size-4 ${qrMode === 'poll' ? '' : 'invisible'}`} aria-hidden="true" />
              Poll
            </Button>
            <Button
              type="button"
              size="sm"
              variant={qrMode === 'feedback' ? 'primary' : 'outline'}
              className="ui-touch-target"
              aria-pressed={qrMode === 'feedback'}
              onClick={() => setQrMode('feedback')}
            >
              <Check className={`size-4 ${qrMode === 'feedback' ? '' : 'invisible'}`} aria-hidden="true" />
              Feedback
            </Button>
          </div>
          <div role="status" className="text-sm font-semibold text-text-inverse">{qrLink.prompt}</div>
          <div className="poll-presenter-qr-frame max-w-full">
            <EventQrCode link={qrLink} size={176} />
          </div>
          <code className="max-w-full break-all text-sm text-text-inverse">{qrLink.path}</code>
          <div className="text-xs text-text-subtle">
            Shortcuts: <strong>F</strong> full screen · <strong>C</strong> close ·{' '}
            <strong>R</strong> reveal · <strong>← / →</strong> switch
          </div>
        </aside>
      </div>
    </div>
  );
}
