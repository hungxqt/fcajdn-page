import { useCallback, useEffect, useRef, useState } from 'react';
import { Bell, Calendar, Layers } from 'lucide-react';
import { Link, useParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { CalendarSubscribeDialog } from '../../components/calendar/CalendarSubscribeDialog';
import { DateGroupedEventList } from '../../components/events/DateGroupedEventList';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import {
  buildPublicCalendarFeedUrl,
  getPublicSeries,
  upsertNotificationSubscription,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventSeriesDetailView } from '../../types/api';

export function SeriesDetailPage() {
  const { seriesId } = useParams<{ seriesId: string }>();
  const { user } = useAuth();
  const [detail, setDetail] = useState<EventSeriesDetailView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [subscribedMsg, setSubscribedMsg] = useState<string | null>(null);
  const [subscribing, setSubscribing] = useState(false);
  const [subscribeDialogOpen, setSubscribeDialogOpen] = useState(false);
  const detailRef = useRef(detail);
  useEffect(() => {
    detailRef.current = detail;
  }, [detail]);

  useDocumentTitle(detail ? detail.title : 'Event series');

  const loadSeriesDetail = useCallback(
    (signal?: AbortSignal, silent = false) => {
      if (!seriesId) return;
      const skipSpinner = silent && detailRef.current !== null;
      void Promise.resolve()
        .then(() => {
          if (signal?.aborted) return null;
          if (!skipSpinner) setLoading(true);
          return getPublicSeries(seriesId, signal);
        })
        .then((res) => {
          if (res && !signal?.aborted) {
            setDetail(res);
            setError(null);
          }
        })
        .catch((err) => {
          if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
            setError(getFriendlyErrorMessage(err));
          }
        })
        .finally(() => {
          if (!signal?.aborted && !skipSpinner) setLoading(false);
        });
    },
    [seriesId],
  );

  useEffect(() => {
    if (!seriesId) return;
    const controller = new AbortController();
    loadSeriesDetail(controller.signal, false);
    return () => controller.abort();
  }, [seriesId, loadSeriesDetail]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:series', 'public:events'],
    enabled: Boolean(seriesId),
    onEvent: () => loadSeriesDetail(undefined, true),
    onResync: () => loadSeriesDetail(undefined, true),
  });

  if (loading) return <LoadingState label="Loading series..." />;
  if (error || !detail) {
    return (
      <Card>
        <Alert tone="destructive">{error || 'Event series not found.'}</Alert>
        <Button asChild className="ui-mt-4">
          <Link to="/series">← All series</Link>
        </Button>
      </Card>
    );
  }

  const feedUrl = buildPublicCalendarFeedUrl({ series: detail.slug });

  const handleFollowSeries = async () => {
    if (!user || subscribing) return;
    setSubscribing(true);
    try {
      await upsertNotificationSubscription({ series_id: detail.id, email_enabled: true });
      setSubscribedMsg(`Subscribed to email alerts for ${detail.title}.`);
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSubscribing(false);
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <Button asChild variant="outline" size="sm">
          <Link to="/series">← All series</Link>
        </Button>
        <Button asChild variant="outline" size="sm">
          <Link to="/events">Browse events</Link>
        </Button>
      </div>

      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div className="min-w-0 flex-1 basis-72">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-2">
              <Badge tone="outline">
                <Layers className="size-3" aria-hidden="true" />
                Series
              </Badge>
              {detail.region ? <Badge tone="neutral">{detail.region}</Badge> : null}
            </div>
            <h1 className="ui-m-0 wrap-anywhere text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
              {detail.title}
            </h1>
            {detail.description ? (
              <p className="ui-m-0 mt-3 text-text-muted max-w-(--layout-reading-max)">
                {detail.description}
              </p>
            ) : null}
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            {user ? (
              <Button loading={subscribing} onClick={() => void handleFollowSeries()}>
                <Bell className="size-ext-16" aria-hidden="true" />
                Follow series
              </Button>
            ) : null}
            <Button
              variant="outline"
              onClick={() => setSubscribeDialogOpen(true)}
            >
              <Calendar className="size-ext-16" aria-hidden="true" />
              Subscribe .ics
            </Button>
          </div>
        </div>
        {subscribedMsg ? <Alert tone="success" className="mt-4">{subscribedMsg}</Alert> : null}
      </Card>

      <CalendarSubscribeDialog
        open={subscribeDialogOpen}
        onClose={() => setSubscribeDialogOpen(false)}
        title={`Subscribe to ${detail.title}`}
        calendarName={`FCAJ Da Nang - ${detail.title}`}
        feedUrl={feedUrl}
        allowAlarmQuery
      />

      {detail.events.length === 0 ? (
        <EmptyState
          title="No published events in this series yet"
          description="Upcoming and past events linked to this series will appear here."
        />
      ) : (
        <DateGroupedEventList events={detail.events} headingLevel={2} sortDirection="upcoming-first" />
      )}
    </div>
  );
}
