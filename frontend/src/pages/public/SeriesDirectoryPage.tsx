import { useCallback, useEffect, useRef, useState } from 'react';
import { CalendarDays, Layers, MapPin } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { listPublicSeries } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventSeriesView } from '../../types/api';

export function SeriesDirectoryPage() {
  useDocumentTitle('Event series & chapters');
  const [series, setSeries] = useState<EventSeriesView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const hasLoadedRef = useRef(false);

  const loadSeries = useCallback((signal?: AbortSignal, silent = false) => {
    listPublicSeries(false, signal)
      .then((res) => {
        if (!signal?.aborted) {
          setSeries(res.data);
          setError(null);
          hasLoadedRef.current = true;
        }
      })
      .catch((err) => {
        if (!(err instanceof DOMException && err.name === 'AbortError')) {
          if (!(silent && hasLoadedRef.current)) {
            setError(getFriendlyErrorMessage(err));
          }
        }
      })
      .finally(() => {
        if (!signal?.aborted && !silent) setLoading(false);
      });
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    loadSeries(controller.signal, false);
    return () => controller.abort();
  }, [loadSeries]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:series', 'public:events'],
    onEvent: () => loadSeries(undefined, true),
    onResync: () => loadSeries(undefined, true),
  });

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4 border-0 border-b border-solid border-border-hairline pb-6">
        <div className="min-w-0">
          <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
            Recurring programs
          </p>
          <h1 className="ui-m-0 pt-2 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
            Event series &amp; chapters
          </h1>
          <p className="ui-m-0 mt-2 text-text-muted">
            Follow recurring meetups, cloud workshops, and study jams by track or region.
          </p>
        </div>
        <Button asChild variant="outline">
          <Link to="/events">Browse events</Link>
        </Button>
      </header>

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading ? (
        <LoadingState label="Loading event series..." />
      ) : series.length === 0 ? (
        <EmptyState
          title="No active event series yet"
          description="Organizers can group recurring meetups and workshops into series here."
        />
      ) : (
        <div className="grid min-w-0 grid-cols-1 ui-gap-4 md:grid-cols-2 lg:grid-cols-3">
          {series.map((item) => (
            <Card key={item.id} interactive className="ui-flex ui-flex-col ui-gap-3">
              <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                <h2 className="ui-m-0 min-w-0 flex-1 basis-40 text-lg font-semibold text-text-strong flex items-center gap-2">
                  <Layers className="size-ext-16 shrink-0" aria-hidden="true" />
                  <Link to={`/series/${encodeURIComponent(item.slug)}`} className="min-w-0 wrap-anywhere underline underline-offset-2">
                    {item.title}
                  </Link>
                </h2>
                <Badge tone={item.upcoming_event_count > 0 ? 'ink' : 'outline'}>
                  {item.upcoming_event_count} upcoming
                </Badge>
              </div>
              {item.description ? (
                <p className="ui-m-0 text-sm text-text-muted line-clamp-3">{item.description}</p>
              ) : null}
              <div className="mt-auto ui-flex ui-flex-wrap items-center justify-between gap-2 text-xs text-text-subtle">
                {item.region ? (
                  <span className="flex items-center gap-1">
                    <MapPin className="size-3" aria-hidden="true" />
                    {item.region}
                  </span>
                ) : (
                  <span />
                )}
                <span className="flex items-center gap-1 tabular-nums">
                  <CalendarDays className="size-3" aria-hidden="true" />
                  {item.public_event_count} events total
                </span>
              </div>
            </Card>
          ))}
        </div>
      )}
    </div>
  );
}
