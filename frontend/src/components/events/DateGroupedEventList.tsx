import { useMemo } from 'react';
import type { EventSummaryView } from '@/types/api';
import { eventDateKey, formatEventDateHeading } from '@/lib/eventFormat';
import { EventRowCard } from './EventRowCard';

interface EventGroup {
  key: string;
  startsAt: string;
  events: EventSummaryView[];
}

export function DateGroupedEventList({ events }: { events: EventSummaryView[] }) {
  const groups = useMemo(() => {
    const grouped = new Map<string, EventGroup>();
    [...events]
      .sort((a, b) => new Date(a.starts_at).getTime() - new Date(b.starts_at).getTime())
      .forEach((event) => {
        const key = eventDateKey(event.starts_at);
        const group = grouped.get(key);
        if (group) group.events.push(event);
        else grouped.set(key, { key, startsAt: event.starts_at, events: [event] });
      });
    return [...grouped.values()];
  }, [events]);

  return (
    <div className="flex flex-col gap-7 md:gap-8">
      {groups.map((group) => {
        const heading = formatEventDateHeading(group.startsAt);
        return (
          <section key={group.key} aria-labelledby={`event-date-${group.key}`} className="grid min-w-0 grid-cols-1 gap-4 md:grid-cols-8 lg:grid-cols-12">
            <div className="hidden md:col-span-2 md:block">
              <h2
                id={`event-date-${group.key}`}
                className="sticky top-ext-64 m-0 border-0 border-t border-solid border-border-focus pt-4 font-mono text-sm font-semibold uppercase tracking-heading text-text-strong tabular-nums"
              >
                <span className="block text-text-muted">{heading.weekday}</span>
                <span className="mt-1 block text-2xl">{heading.date}</span>
              </h2>
            </div>
            <div className="min-w-0 md:col-span-6 lg:col-span-10">
              <h2
                className="mt-0 mb-3 border-0 border-t border-solid border-border-focus pt-3 font-mono text-sm font-semibold uppercase tracking-heading text-text-strong tabular-nums md:hidden"
              >
                {heading.weekday} {heading.date}
              </h2>
              <ul className="m-0 flex min-w-0 list-none flex-col gap-3 p-0">
                {group.events.map((event) => <EventRowCard key={event.id} event={event} />)}
              </ul>
            </div>
          </section>
        );
      })}
    </div>
  );
}
