import { useMemo } from 'react';
import { RefreshCw } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
import { AccountFrame } from '../../components/me/AccountFrame';
import { EventParticipationCard } from '../../components/me/EventParticipationCard';
import { MyVolunteerAssignmentsSection } from '../../components/volunteers/MyVolunteerAssignmentsSection';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/Feedback';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/shadcn/tabs';
import { MAX_PAGES, useMyEvents } from '../../hooks/useMyEvents';
import { pinTodayEvents, splitMyEvents, type MyEvent } from '../../lib/myEvents';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

type MyEventsTab = 'upcoming' | 'past';

function EventList({
  entries,
  past,
  label,
  today = [],
}: {
  entries: MyEvent[];
  past: boolean;
  label: string;
  /** Events of today with an approved ticket, pinned above the rest. */
  today?: MyEvent[];
}) {
  return (
    <ul aria-label={label} className="ui-m-0 ui-flex ui-flex-col ui-gap-3 p-0">
      {today.map((entry) => (
        <EventParticipationCard key={entry.eventId} entry={entry} past={false} today />
      ))}
      {entries.map((entry) => (
        <EventParticipationCard key={entry.eventId} entry={entry} past={past} />
      ))}
    </ul>
  );
}

/** "My events": one card per event the member applied to, registered for or speaks at. */
export function MyEventsPage() {
  useDocumentTitle('My events');
  const [searchParams, setSearchParams] = useSearchParams();
  const tab: MyEventsTab = searchParams.get('tab') === 'past' ? 'past' : 'upcoming';
  const { entries, loading, error, truncated, loadedAt, reload } = useMyEvents();
  const { upcoming, past } = useMemo(() => splitMyEvents(entries, loadedAt), [entries, loadedAt]);
  const pinned = useMemo(() => pinTodayEvents(upcoming, loadedAt), [upcoming, loadedAt]);
  const currentTabEmpty = !(loading && entries.length === 0) && !error && (tab === 'past' ? past : upcoming).length === 0;
  const browseEvents = (
    <Button asChild className="min-h-ext-48">
      <Link to="/events">Browse events</Link>
    </Button>
  );

  const selectTab = (next: string) => {
    const params = new URLSearchParams(searchParams);
    if (next === 'past') params.set('tab', 'past');
    else params.delete('tab');
    setSearchParams(params, { replace: true });
  };

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
        <header className="grid ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
          <h1 className="m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">My events</h1>
          <div className="ui-flex ui-flex-wrap ui-gap-2">
            <Button asChild variant="outline" className="min-h-ext-48">
              <Link to="/me/engagement">Badges &amp; calendar feed</Link>
            </Button>
            {!currentTabEmpty ? browseEvents : null}
          </div>
        </header>

        {loading && entries.length === 0 ? (
          <div className="grid ui-gap-3" role="status" aria-label="Loading your events">
            <div className="h-ext-64 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
            <div className="h-ext-64 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
          </div>
        ) : error ? (
          <Alert
            tone="destructive"
            action={
              <Button variant="outline" size="sm" onClick={() => void reload()}>
                <RefreshCw className="size-ext-16" aria-hidden="true" /> Try again
              </Button>
            }
          >
            Could not load your events. {error}
          </Alert>
        ) : (
          <>
            {truncated ? (
              <Alert tone="warning">
                You have more than {MAX_PAGES * 100} entries. Only the first {MAX_PAGES * 100} are shown.
              </Alert>
            ) : null}
            <Tabs value={tab} onValueChange={selectTab}>
              <TabsList aria-label="My events" className="w-full sm:w-fit">
                <TabsTrigger value="upcoming" className="min-h-ext-48 gap-2 whitespace-nowrap"><span>Upcoming</span>
                  <span className="rounded-lg bg-surface-muted px-2 text-xs tabular-nums" data-slot="tab-count">{upcoming.length}</span>
                </TabsTrigger>
                <TabsTrigger value="past" className="min-h-ext-48 gap-2 whitespace-nowrap"><span>Past</span>
                  <span className="rounded-lg bg-surface-muted px-2 text-xs tabular-nums" data-slot="tab-count">{past.length}</span>
                </TabsTrigger>
              </TabsList>
              <TabsContent value="upcoming">
                {upcoming.length === 0 ? (
                  <EmptyState
                    title="No upcoming events"
                    description={
                      past.length > 0
                        ? 'Events you attended or applied to earlier are in the Past tab.'
                        : 'Find an event you are interested in and apply to attend.'
                    }
                    action={currentTabEmpty ? browseEvents : undefined}
                  />
                ) : (
                  <EventList entries={pinned.later} today={pinned.today} past={false} label="Upcoming events" />
                )}
              </TabsContent>
              <TabsContent value="past">
                {past.length === 0 ? (
                  <EmptyState
                    title="No past events yet"
                    description="Events you applied to or joined will appear here after they end."
                    action={currentTabEmpty ? browseEvents : undefined}
                  />
                ) : (
                  <EventList entries={past} past label="Past events" />
                )}
              </TabsContent>
            </Tabs>
            <MyVolunteerAssignmentsSection nowMs={loadedAt} />
          </>
        )}
      </div>
    </AccountFrame>
  );
}
