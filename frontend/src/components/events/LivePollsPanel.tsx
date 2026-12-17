import { BarChart3, RefreshCw, WifiOff } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { fetchPublicEventPolls } from '../../lib/livePollsApi';
import { useConditionalPoll } from '../../lib/polling';
import type { EventPollsListView, PublicEventPollView } from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { LiveStatusBadge } from '../ui/LiveStatusBadge';
import { LivePollCard } from './LivePollCard';

export interface LivePollsPanelProps {
  eventId: string;
  /** `live` during the live window; `archive` shows read-only results after the event. */
  mode: 'live' | 'archive';
  loginHref: string;
  externalVisible?: boolean;
  /** Told whether the panel shows anything, so the parent can collapse an empty live area. */
  onContentChange?: (hasContent: boolean) => void;
}

/**
 * Live polls and quizzes opened by the organizer. Renders nothing until a poll exists, so the page
 * never shows an empty "no polls" block; the list keeps refreshing in the background while live.
 */
export function LivePollsPanel({
  eventId,
  mode,
  loginHref,
  externalVisible = true,
  onContentChange,
}: LivePollsPanelProps) {
  const panelRef = useRef<HTMLElement | null>(null);
  const [liveAnnouncement, setLiveAnnouncement] = useState('');
  const isArchive = mode === 'archive';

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
    enabled: true,
    fetcher,
    getIntervalMs,
    jitterMs: 500,
    elementRef: panelRef,
    externalVisible: isArchive ? true : externalVisible,
    resetKey: `${eventId}:${mode}`,
    onData: handlePollSnapshot,
    realtime: isArchive ? undefined : realtimeConfig,
  });

  const handleVoteRecorded = (updatedPoll: PublicEventPollView, message: string) => {
    setLiveAnnouncement(`${message} ${updatedPoll.question}`);
    if (!data) return;
    const nextPolls = data.polls.map((item) =>
      item.id === updatedPoll.id ? updatedPoll : item,
    );
    updateSnapshot({ ...data, polls: nextPolls });
  };

  const polls = data?.polls ?? [];
  const openCount = polls.filter((p) => p.status === 'open').length;
  const hasContent = polls.length > 0 || Boolean(error && !data && !isArchive);

  useEffect(() => {
    onContentChange?.(hasContent);
  }, [hasContent, onContentChange]);

  // Nothing to show yet. The empty element stays mounted (and observable) so the list keeps
  // refreshing and the panel appears as soon as the organizer opens a poll.
  if (!hasContent) {
    return <section ref={panelRef} aria-hidden="true" data-slot="live-polls-panel" data-empty="true" />;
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
            {isArchive ? 'Poll and quiz results' : 'Live polls & quizzes'}
          </h2>
          {!isArchive ? <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} /> : null}
          {!isArchive && openCount > 0 ? <Badge tone="ink">{openCount} open now</Badge> : null}
        </div>
        {!isArchive ? (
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

      {!isArchive && (isOffline || isReconnecting) ? (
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

      {error && !data ? (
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
