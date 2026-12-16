import { BarChart3, RefreshCw, WifiOff } from 'lucide-react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { fetchPublicEventPolls } from '../../lib/livePollsApi';
import { useConditionalPoll } from '../../lib/polling';
import type { EventPollsListView, PublicEventPollView } from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { LiveStatusBadge } from '../ui/LiveStatusBadge';
import { LivePollCard } from './LivePollCard';

export interface LivePollsPanelProps {
  eventId: string;
  eventStatus: string;
  loginHref: string;
  externalVisible?: boolean;
}

export function LivePollsPanel({
  eventId,
  eventStatus,
  loginHref,
  externalVisible = true,
}: LivePollsPanelProps) {
  const panelRef = useRef<HTMLElement | null>(null);
  const [liveAnnouncement, setLiveAnnouncement] = useState('');

  const enabled = eventStatus !== 'draft' && eventStatus !== 'cancelled';
  const isCompleted = eventStatus === 'completed';

  const fetcher = useCallback(
    ({ etag, signal }: { etag: string | null; signal: AbortSignal }) =>
      fetchPublicEventPolls(eventId, { etag, signal }),
    [eventId],
  );

  const getIntervalMs = useCallback(
    (snapshot: EventPollsListView | null) => snapshot?.recommended_poll_interval_ms ?? 20_000,
    [],
  );

  const handlePollSnapshot = useCallback(
    (nextData: EventPollsListView, prevData: EventPollsListView | null) => {
      if (!prevData) return;
      const prevById = new Map(prevData.polls.map((p) => [p.id, p]));
      for (const poll of nextData.polls) {
        const prevPoll = prevById.get(poll.id);
        if (!prevPoll && poll.status === 'open') {
          setLiveAnnouncement(`New live poll opened: ${poll.question}`);
          return;
        }
        if (prevPoll && !prevPoll.answer_revealed_at && poll.answer_revealed_at) {
          setLiveAnnouncement(`Correct answer revealed for: ${poll.question}`);
          return;
        }
        if (prevPoll?.status === 'open' && poll.status === 'closed') {
          setLiveAnnouncement(`Poll closed: ${poll.question}`);
          return;
        }
      }
    },
    [],
  );

  const realtimeConfig = useMemo(
    () => ({
      module: 'realtime.live_qa' as const,
      topics: [`event:${eventId}:polls`],
      fallbackOnlyWhenRealtimeEnabled: false,
    }),
    [eventId],
  );

  const {
    data,
    loading,
    error,
    isReconnecting,
    isOffline,
    refresh,
    updateSnapshot,
  } = useConditionalPoll<EventPollsListView>({
    enabled,
    fetcher,
    getIntervalMs,
    jitterMs: 500,
    elementRef: panelRef,
    externalVisible: isCompleted ? true : externalVisible,
    resetKey: eventId,
    onData: handlePollSnapshot,
    realtime: realtimeConfig,
  });

  const handleVoteRecorded = (updatedPoll: PublicEventPollView, message: string) => {
    setLiveAnnouncement(`${message} ${updatedPoll.question}`);
    if (!data) return;
    const nextPolls = data.polls.map((item) =>
      item.id === updatedPoll.id ? updatedPoll : item,
    );
    updateSnapshot({ ...data, polls: nextPolls });
  };

  if (!enabled) {
    return null;
  }

  const polls = data?.polls ?? [];
  const openCount = polls.filter((p) => p.status === 'open').length;

  if (isCompleted && loading && !data && !error) {
    return <section ref={panelRef} hidden aria-hidden="true" />;
  }
  if (isCompleted && !loading && !error && polls.length === 0) {
    return null;
  }

  return (
    <section ref={panelRef} aria-labelledby="event-live-polls-heading" data-slot="live-polls-panel">
      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {liveAnnouncement}
      </div>

      <div className="ui-mb-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <h2
            id="event-live-polls-heading"
            className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-lg font-semibold tracking-heading text-text-strong"
          >
            <BarChart3 className="size-5" aria-hidden="true" />
            {isCompleted ? `Event polls & quizzes (${polls.length})` : `Live polls & quizzes (${polls.length})`}
          </h2>
          {!isCompleted ? (
            <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} />
          ) : null}
          {openCount > 0 ? <Badge tone="ink">{openCount} open now</Badge> : null}
        </div>
        {!isCompleted ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={loading}
            onClick={() => void refresh()}
          >
            <RefreshCw className="size-4" aria-hidden="true" />
            Refresh
          </Button>
        ) : null}
      </div>

      {isOffline || isReconnecting ? (
        <Alert
          tone="warning"
          className="ui-mb-4"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => void refresh()}>
              Reconnect
            </Button>
          }
        >
          <span className="ui-flex ui-items-center ui-gap-2">
            <WifiOff className="size-4 shrink-0" aria-hidden="true" />
            {isOffline
              ? 'You appear to be offline. Live poll updates will resume automatically.'
              : 'Reconnecting to live polls… showing the latest loaded results.'}
          </span>
        </Alert>
      ) : null}

      {loading && !data ? (
        <LoadingState label="Loading live polls…" />
      ) : error && !data ? (
        <Alert
          tone="destructive"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => void refresh()}>
              Try again
            </Button>
          }
        >
          {error}
        </Alert>
      ) : polls.length === 0 ? (
        <EmptyState
          title="No live polls right now"
          description="Live polls and mini-quizzes opened by the organizer during the event appear here automatically."
        />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-4">
          {polls.map((poll) => (
            <LivePollCard
              key={poll.id}
              eventId={eventId}
              poll={poll}
              loginHref={loginHref}
              onVoteRecorded={handleVoteRecorded}
            />
          ))}
        </div>
      )}
    </section>
  );
}
