import { Link } from 'react-router-dom';
import { ArrowRight, CalendarClock, CircleCheck, CircleX, MapPin } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import {
  eventStatusText,
  formatEventDate,
  formatEventLocation,
  formatEventTimeRange,
  locationTypeText,
} from '@/lib/eventFormat';

function availabilityText(event: EventSummaryView): string {
  if (event.status !== 'published') return eventStatusText(event.status);
  if (event.seats_remaining > 0) return `Còn ${event.seats_remaining} chỗ`;
  if (event.registration_window?.waitlist_available) return 'Đang nhận danh sách chờ';
  return 'Hết chỗ';
}

export function EventRowCard({ event, showDate = false }: { event: EventSummaryView; showDate?: boolean }) {
  const StatusIcon = event.status === 'cancelled' ? CircleX : event.status === 'completed' ? CircleCheck : CalendarClock;
  return (
    <li className="m-0 list-none">
      <Link
        to={`/events/${event.id}`}
        className="group grid min-w-0 grid-cols-1 gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-none focus-visible:shadow-focus active:bg-surface-hover md:grid-cols-4 md:items-center md:p-7 motion-reduce:transition-none"
      >
        <div className="min-w-0 md:col-span-3">
          {showDate ? (
            <p className="mt-0 mb-2 font-mono text-xs font-medium uppercase tracking-heading text-text-muted tabular-nums md:hidden">
              {formatEventDate(event.starts_at)} · {formatEventTimeRange(event.starts_at, event.ends_at)}
            </p>
          ) : null}
          <div className="flex flex-wrap items-center gap-2 text-xs font-medium text-text-muted">
            <span className="inline-flex items-center gap-1 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-1">
              {locationTypeText(event.location.type)}
            </span>
            {event.speaker_application_window.is_open ? (
              <span className="inline-flex items-center rounded-lg border border-dashed border-border-default bg-surface-base px-3 py-1 text-text-default">
                Mở CFP
              </span>
            ) : null}
          </div>
          <h3 className="mt-3 mb-0 text-balance text-lg font-semibold leading-heading tracking-heading text-text-strong md:text-2xl">
            {event.title}
          </h3>
          <div className="mt-4 grid gap-2 text-sm text-text-muted sm:grid-cols-2">
            <span className="flex min-w-0 items-start gap-2 font-mono tabular-nums">
              <CalendarClock className="mt-1 size-ext-16 shrink-0" aria-hidden="true" />
              <span>{formatEventTimeRange(event.starts_at, event.ends_at)} GMT+7</span>
            </span>
            <span className="flex min-w-0 items-start gap-2">
              <MapPin className="mt-1 size-ext-16 shrink-0" aria-hidden="true" />
              <span className="min-w-0 break-words">{formatEventLocation(event.location)}</span>
            </span>
          </div>
        </div>
        <div className="flex min-w-0 items-center justify-between gap-4 border-0 border-t border-solid border-border-hairline pt-4 md:min-w-ext-64 md:flex-col md:items-end md:justify-center md:border-t-0 md:border-l md:py-2 md:pl-6">
          <span className="inline-flex items-center gap-2 text-sm font-medium text-text-default">
            <StatusIcon className="size-ext-16" aria-hidden="true" />
            {availabilityText(event)}
          </span>
          <span className="inline-flex items-center gap-1 text-sm font-medium text-text-strong">
            Chi tiết <ArrowRight className="size-ext-16 transition-transform duration-instant group-hover:translate-x-1 motion-reduce:transition-none" aria-hidden="true" />
          </span>
          <span className="sr-only">{event.registered_count}/{event.capacity} chỗ đã xác nhận</span>
        </div>
      </Link>
    </li>
  );
}
