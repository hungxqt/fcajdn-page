import { useEffect, useMemo, useRef, useState } from 'react';
import { ChevronRight } from 'lucide-react';
import { Link, useLocation } from 'react-router-dom';
import { ApiError, apiFetch } from '@/lib/api';
import type { EventView } from '@/types/api';
import { cn } from '@/lib/utils';
import {
  getEventSubNavKey,
  type EventSubNavKey,
} from './adminNav';

interface EventSubNavItem {
  key: EventSubNavKey;
  label: string;
  path: string;
  status?: string;
}

function withEventQuery(
  path: string,
  currentSearch: string,
  eventId: string,
  status?: string,
): string {
  const params = new URLSearchParams(currentSearch);
  params.set('event_id', eventId);
  if (status) params.set('status', status);
  else params.delete('status');
  const query = params.toString();
  return query ? `${path}?${query}` : path;
}

export function EventSubNav({ eventId }: { eventId: string }) {
  const { pathname, search } = useLocation();
  const currentKey = getEventSubNavKey(pathname);
  const scrollRef = useRef<HTMLElement>(null);
  const [title, setTitle] = useState<string | null>(null);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    const controller = new AbortController();

    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, {
      signal: controller.signal,
    })
      .then((event) => setTitle(event.title))
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        if (error instanceof ApiError && error.status === 404) {
          setLoadError(true);
          return;
        }
        setLoadError(true);
      });

    return () => controller.abort();
  }, [eventId]);

  const items = useMemo<EventSubNavItem[]>(
    () => [
      { key: 'overview', label: 'Tổng quan', path: `/admin/events/${encodeURIComponent(eventId)}` },
      {
        key: 'registrations',
        label: 'Hàng chờ duyệt',
        path: '/admin/registrations',
        status: 'pending',
      },
      { key: 'waitlist', label: 'Waitlist', path: '/admin/waitlist' },
      { key: 'check-in', label: 'Check-in', path: '/admin/check-in' },
      { key: 'submissions', label: 'Submissions', path: '/admin/review' },
      { key: 'email', label: 'Email', path: '/admin/notifications' },
    ],
    [eventId],
  );

  return (
    <section className="min-w-0 border-b border-border-hairline bg-surface-base pb-4" aria-labelledby="event-subnav-title">
      <div className="ui-flex min-w-0 ui-items-center ui-gap-3 px-ext-16 md:px-7 lg:px-ext-32">
        <p
          id="event-subnav-title"
          className={cn(
            'ui-m-0 min-w-0 truncate font-sans text-sm font-semibold text-text-strong',
            !title && 'text-text-muted',
          )}
          aria-live="polite"
        >
          {title ?? (loadError ? 'Không tải được tên sự kiện' : 'Đang tải sự kiện…')}
        </p>
      </div>
      <div className="relative">
        <nav
          ref={scrollRef}
          aria-label="Điều hướng sự kiện quản trị"
          className="mt-3 overflow-x-auto px-ext-16 pb-1 pr-ext-64 md:px-7 lg:px-ext-32"
        >
        <ul className="ui-m-0 ui-flex w-max min-w-full list-none ui-gap-1 p-0">
          {items.map((item) => {
            const isCurrent = currentKey === item.key;
            const to =
              item.key === 'overview'
                ? `${item.path}${search}`
                : withEventQuery(item.path, search, eventId, item.status);

            return (
              <li key={item.key} className="scroll-mr-ext-64 md:scroll-mr-0">
                <Link
                  to={to}
                  data-slot="event-subnav-link"
                  aria-current={isCurrent ? 'page' : undefined}
                  className={cn(
                    'ui-flex min-h-11 box-border ui-items-center whitespace-nowrap rounded-lg border border-transparent px-4 py-2 font-sans text-sm font-medium text-text-muted no-underline outline-hidden transition-colors duration-150 hover:bg-surface-hover hover:text-text-strong focus-visible:shadow-focus active:bg-action-secondary-hover active:text-text-strong motion-reduce:transition-none',
                    isCurrent && 'bg-action-primary text-text-inverse hover:bg-action-primary-hover hover:text-text-inverse active:bg-action-primary-hover active:text-text-inverse',
                  )}
                >
                  {item.label}
                </Link>
              </li>
            );
          })}
          <li aria-hidden="true" className="w-ext-64 shrink-0 md:hidden" />
        </ul>
        </nav>
        <button
          type="button"
          aria-label="Xem thêm mục điều hướng sự kiện"
          className="absolute bottom-1 right-ext-16 inline-flex h-ext-48 w-ext-48 items-center justify-center rounded-l-md border-0 border-l border-solid border-border-hairline bg-surface-base text-text-default outline-hidden transition-colors duration-150 hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none md:hidden"
          onClick={() => {
            const nav = scrollRef.current;
            if (!nav) return;
            nav.scrollBy({
              left: nav.clientWidth * 0.75,
              behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches
                ? 'auto'
                : 'smooth',
            });
          }}
        >
          <ChevronRight aria-hidden="true" className="size-5" />
        </button>
      </div>
    </section>
  );
}
