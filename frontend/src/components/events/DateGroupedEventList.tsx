import { createElement, useMemo, useState } from 'react';
import type { EventSummaryView, RecommendedEventItemView } from '@/types/api';
import { eventDateKey, formatEventDateHeading } from '@/lib/eventFormat';
import { isPastEvent } from '@/lib/eventPhase';
import { compareUpcomingThenPast } from '@/lib/monthFilter';
import { EventRowCard } from './EventRowCard';

interface EventGroup {
  key: string;
  startsAt: string;
  events: EventSummaryView[];
}

type HeadingLevel = 2 | 3;
type SortDirection = 'ascending' | 'descending' | 'upcoming-first';

export function DateGroupedEventList({
  events,
  headingLevel = 2,
  sortDirection = 'ascending',
  discovery = false,
  recommendationReasons,
}: {
  events: EventSummaryView[];
  headingLevel?: HeadingLevel;
  sortDirection?: SortDirection;
  discovery?: boolean;
  recommendationReasons?: ReadonlyMap<string, RecommendedEventItemView['reasons']>;
}) {
  const [nowMs] = useState(() => Date.now());
  const groups = useMemo(() => {
    const direction = sortDirection === 'ascending' ? 1 : -1;
    const grouped = new Map<string, EventGroup>();
    [...events]
      .sort((a, b) =>
        sortDirection === 'upcoming-first'
          ? compareUpcomingThenPast(a, b, nowMs)
          : direction * (new Date(a.starts_at).getTime() - new Date(b.starts_at).getTime()),
      )
      .forEach((event) => {
        const key = eventDateKey(event.starts_at);
        const group = grouped.get(key);
        if (group) group.events.push(event);
        else grouped.set(key, { key, startsAt: event.starts_at, events: [event] });
      });
    return [...grouped.values()];
  }, [events, nowMs, sortDirection]);

  const eventHeadingLevel = headingLevel === 2 ? 3 : 4;

  return (
    <div>
      {groups.map((group) => {
        const heading = formatEventDateHeading(group.startsAt);
        const past = group.events.every((event) => isPastEvent(event));
        const phase = past ? 'past' : 'upcoming';
        const format = group.events.find((event) => !isPastEvent(event))?.location.type ?? group.events[0]?.location.type;
        const desktopId = `event-date-${group.key}-desktop`;
        const mobileId = `event-date-${group.key}-mobile`;
        return (
          <section key={group.key} aria-labelledby={`${desktopId} ${mobileId}`} className="grid min-w-0 grid-cols-1 ui-gap-4 pb-7 last:pb-0 md:grid-cols-8 md:pb-8 lg:grid-cols-12">
            <div className="hidden md:col-span-1 md:block lg:col-span-2">
              {createElement(
                `h${headingLevel}`,
                {
                  id: desktopId,
                  className: 'event-date-heading sticky top-ext-64 ui-m-0 pt-4 font-mono text-sm font-semibold uppercase tracking-heading tabular-nums',
                  'data-phase': phase,
                  'data-format': format,
                },
                <>
                  <span className="event-date-weekday block">{heading.weekday}</span>
                  <span className="block pt-1 text-2xl">{heading.date}</span>
                </>,
              )}
            </div>
            <div className="min-w-0 md:col-span-7 lg:col-span-10">
              {createElement(
                `h${headingLevel}`,
                {
                  id: mobileId,
                  className: 'event-date-heading ui-m-0 pt-3 pb-3 font-mono text-sm font-semibold uppercase tracking-heading tabular-nums md:hidden',
                  'data-phase': phase,
                  'data-format': format,
                },
                `${heading.weekday} ${heading.date}`,
              )}
              <ul className="ui-m-0 ui-flex ui-flex-col ui-gap-4 min-w-0 list-none p-0">
                {group.events.map((event, index) => (
                  <EventRowCard
                    key={event.id}
                    event={event}
                    headingLevel={eventHeadingLevel}
                    deferred={group !== groups[0] || index >= 3}
                    discovery={discovery}
                    recommendationReasons={recommendationReasons?.get(event.id)}
                  />
                ))}
              </ul>
            </div>
          </section>
        );
      })}
    </div>
  );
}
