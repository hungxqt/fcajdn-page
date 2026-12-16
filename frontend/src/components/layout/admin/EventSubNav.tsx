import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { useEventStream } from '@/hooks/useEventStream';
import { apiFetch } from '@/lib/api';
import type { EventView } from '@/types/api';
import { cn } from '@/lib/utils';
import { getEventSubNavKey, type EventSubNavKey } from './adminNav';

export function EventSubNav({ eventId }: { eventId: string }) {
  const { pathname, search } = useLocation();
  const currentKey = getEventSubNavKey(pathname);
  if (currentKey === 'event-details') return null;

  return <EventPageLinks key={eventId} eventId={eventId} currentKey={currentKey} search={search} />;
}

function EventPageLinks({ eventId, currentKey, search }: {
  eventId: string;
  currentKey: EventSubNavKey | null;
  search: string;
}) {
  const [title, setTitle] = useState<string | null>(null);
  const [loadError, setLoadError] = useState(false);

  const titleLoad = useRef<AbortController | null>(null);
  const active = useRef(false);

  const loadTitle = useCallback(() => {
    if (!active.current) return;
    titleLoad.current?.abort();
    const controller = new AbortController();
    titleLoad.current = controller;
    const { signal } = controller;

    apiFetch<EventView>('/api/v1/events/' + encodeURIComponent(eventId), { signal })
      .then((event) => {
        if (signal.aborted) return;
        setTitle(event.title);
        setLoadError(false);
      })
      .catch(() => {
        if (!signal.aborted) setLoadError(true);
      });
  }, [eventId]);

  useLayoutEffect(() => {
    active.current = true;
    loadTitle();
    return () => {
      active.current = false;
      titleLoad.current?.abort();
    };
  }, [loadTitle]);

  useEventStream({
    module: 'realtime.event_details',
    topics: ['event:' + eventId + ':detail'],
    onEvent: loadTitle,
    onResync: loadTitle,
  });

  const items = [
    { key: 'event-details', label: 'Event details', path: `/admin/events/${encodeURIComponent(eventId)}` },
    { key: 'registrations', label: 'Registration review queue', path: '/admin/registrations' },
    { key: 'check-in', label: 'Check-in', path: '/admin/check-in' },
    { key: 'proposal-review', label: 'Speaker review queue', path: '/admin/review' },
    { key: 'email-log', label: 'Email log', path: '/admin/notifications' },
  ] satisfies { key: EventSubNavKey; label: string; path: string }[];

  return (
    <section className="min-w-0 border-b border-border-hairline bg-surface-base px-ext-16 pb-3 md:px-7 lg:px-ext-32" aria-labelledby="event-subnav-title">
      <p
        id="event-subnav-title"
        className={cn(
          'ui-m-0 min-w-0 wrap-anywhere font-sans text-sm font-semibold',
          title ? 'text-text-strong' : 'text-text-muted',
        )}
        aria-live="polite"
      >
        {title ?? (loadError ? 'Could not load event name' : 'Loading event…')}
      </p>
      <nav aria-label="Event pages" className="mt-2">
        <ul className="ui-m-0 ui-flex ui-flex-wrap list-none ui-gap-1 p-0">
          {items.map((item) => {
            const isCurrent = currentKey === item.key;
            const params = new URLSearchParams({ event_id: eventId });
            if (item.key === 'registrations') params.set('status', 'pending');
            const scopedSearch = isCurrent ? search : `?${params}`;

            return (
              <li key={item.key}>
                <Link
                  to={item.key === 'event-details' ? item.path : `${item.path}${scopedSearch}`}
                  aria-current={isCurrent ? 'page' : undefined}
                  className={cn(
                    'ui-flex min-h-11 box-border ui-items-center rounded-lg border border-transparent px-3 py-2 font-sans text-sm font-medium text-text-muted no-underline outline-hidden transition-colors duration-150 hover:bg-surface-hover hover:text-text-strong focus-visible:shadow-focus active:bg-action-secondary-hover active:text-text-strong motion-reduce:transition-none',
                    isCurrent && 'bg-action-primary text-text-inverse hover:bg-action-primary-hover hover:text-text-inverse active:bg-action-primary-hover active:text-text-inverse',
                  )}
                >
                  {item.label}
                </Link>
              </li>
            );
          })}
        </ul>
      </nav>
    </section>
  );
}
