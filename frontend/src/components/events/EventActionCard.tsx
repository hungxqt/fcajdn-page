import type { ReactNode } from 'react';
import { CalendarDays, Clock3, MapPin } from 'lucide-react';
import { Card } from '../ui/Card';
import { CapacityMeter } from './CapacityMeter';
import { formatEventDateTime } from '../../lib/format';
import type { EventView } from '../../types/api';

function formatDateTime(value: string): string {
  return new Intl.DateTimeFormat('vi-VN', {
    timeZone: 'Asia/Ho_Chi_Minh',
    weekday: 'long',
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(new Date(value));
}

function canViewOnlineUrl(event: EventView): boolean {
  const participation = event.viewer?.participation;
  return Boolean(
    event.viewer?.can_manage ||
    (participation?.type === 'attendee' && participation.status === 'registered') ||
    (participation?.type === 'speaker' && participation.status === 'approved'),
  );
}

function eventLocationLabelForViewer(event: EventView): string {
  const { location } = event;
  const canViewOnline = canViewOnlineUrl(event);
  if (location.type === 'online') {
    return canViewOnline && location.online_url ? 'Online' : 'Online — link hiện sau khi được duyệt';
  }
  return [location.venue_name, location.venue_address].filter(Boolean).join(' · ') || 'Địa điểm sẽ được cập nhật';
}

interface EventActionCardProps {
  event: EventView;
  children: ReactNode;
}

export function EventActionCard({ event, children }: EventActionCardProps) {
  return (
    <Card className="ui-flex ui-flex-col ui-gap-6 p-6" data-slot="event-action-card">
      <h2 className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
        Tham gia sự kiện
      </h2>

      <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-4 text-sm">
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-gap-3">
          <CalendarDays className="ui-mt-2 size-ext-16" aria-hidden="true" />
          <div>
            <dt className="font-medium text-text-strong">Bắt đầu</dt>
            <dd className="ui-m-0 font-mono tabular-nums text-text-muted">{formatDateTime(event.starts_at)} GMT+7</dd>
          </div>
        </div>
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-gap-3">
          <Clock3 className="ui-mt-2 size-ext-16" aria-hidden="true" />
          <div>
            <dt className="font-medium text-text-strong">Kết thúc</dt>
            <dd className="ui-m-0 font-mono tabular-nums text-text-muted">{formatDateTime(event.ends_at)} GMT+7</dd>
          </div>
        </div>
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-gap-3">
          <MapPin className="ui-mt-2 size-ext-16" aria-hidden="true" />
          <div>
            <dt className="font-medium text-text-strong">Địa điểm</dt>
            <dd className="ui-m-0 break-words text-text-muted">{eventLocationLabelForViewer(event)}</dd>
            {event.location.online_url && canViewOnlineUrl(event) ? (
              <a
                className="ui-mt-2 ui-flex min-h-8 ui-items-center rounded-sm font-medium underline underline-offset-4 focus-visible:shadow-focus"
                href={event.location.online_url}
                target="_blank"
                rel="noreferrer"
              >
                Liên kết tham dự trực tuyến
              </a>
            ) : null}
          </div>
        </div>
      </dl>

      {event.status === 'published' ? (
        <CapacityMeter capacity={event.capacity} seatsRemaining={event.seats_remaining} />
      ) : (
        <p className="ui-m-0 rounded-md bg-surface-muted p-4 text-sm font-medium text-text-muted" role="status">
          {event.status === 'cancelled' ? 'Sự kiện đã hủy, không nhận đăng ký.' : 'Sự kiện đã kết thúc, không nhận đăng ký.'}
        </p>
      )}
      {(event.registration_closes_at || event.cancellation_deadline) ? (
        <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-2 border-t border-border-hairline pt-4 text-sm">
          {event.registration_closes_at ? <div className="ui-flex ui-justify-between ui-gap-3"><dt className="text-text-muted">Hạn đăng ký</dt><dd className="ui-m-0 font-mono tabular-nums">{formatEventDateTime(event.registration_closes_at)}</dd></div> : null}
          {event.cancellation_deadline ? <div className="ui-flex ui-justify-between ui-gap-3"><dt className="text-text-muted">Hạn hủy</dt><dd className="ui-m-0 font-mono tabular-nums">{formatEventDateTime(event.cancellation_deadline)}</dd></div> : null}
        </dl>
      ) : null}
      <div className="ui-flex ui-flex-col ui-gap-3 border-t border-border-hairline pt-6">{children}</div>
    </Card>
  );
}
