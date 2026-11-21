import { Link } from 'react-router-dom';
import { Calendar, MapPin, Mic, Users } from 'lucide-react';
import { Badge, Card } from '../ui/Card';
import { EventBannerImage } from './EventBannerImage';
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatLocationLabel,
} from '../../lib/format';
import type { EventSummaryView } from '../../types/api';

export function EventCard({ event, to }: { event: EventSummaryView; to: string }) {
  const isFull = event.seats_remaining !== null && event.seats_remaining <= 0;

  const cardBody = (
    <>
      <div>
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <Badge tone={eventStatusBadgeTone(event.status)}>
            {eventStatusLabel(event.status)}
          </Badge>
          {event.speaker_application_window.is_open ? (
            <Badge tone="outline">
              <Mic size={12} aria-hidden="true" />
              Mở đăng ký diễn giả
            </Badge>
          ) : null}
        </div>

        <h2
          style={{
            margin: '12px 0 0',
            fontSize: 18,
            fontWeight: 600,
            lineHeight: 1.35,
            letterSpacing: '-0.01em',
          }}
        >
          {event.title}
        </h2>
      </div>

      <div className="flex flex-col gap-2 text-sm text-muted">
        <div className="flex items-start gap-2">
          <Calendar size={15} style={{ flexShrink: 0, marginTop: 2 }} aria-hidden="true" />
          <span className="tabular-nums">
            {formatDateRange(event.starts_at, event.ends_at)}
          </span>
        </div>

        <div className="flex items-start gap-2">
          <MapPin size={15} style={{ flexShrink: 0, marginTop: 2 }} aria-hidden="true" />
          <span>{formatLocationLabel(event.location)}</span>
        </div>

        <div className="flex items-center justify-between gap-2 pt-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
          <span className="flex items-center gap-1 tabular-nums text-xs text-subtle">
            <Users size={14} aria-hidden="true" />
            {event.registered_count === null
              ? `Sức chứa mục tiêu: ${event.capacity}`
              : `${event.registered_count}/${event.capacity} chỗ đã xác nhận`}
          </span>
          <span className="text-xs font-medium tabular-nums">
            {event.seats_remaining === null
              ? 'Đơn tham dự chờ duyệt'
              : isFull
                ? 'Hết chỗ'
                : `Còn ${event.seats_remaining} chỗ`}
          </span>
        </div>
      </div>
    </>
  );

  return (
    <Link to={to} style={{ display: 'block', height: '100%' }}>
      <Card
        interactive
        className={
          event.banner
            ? 'event-card-with-banner flex flex-col'
            : 'flex flex-col justify-between gap-4'
        }
        style={{ height: '100%' }}
      >
        {event.banner ? (
          <>
            <EventBannerImage
              banner={event.banner}
              eventTitle={event.title}
              eventStatus={event.status}
            />
            <div className="event-card-body">{cardBody}</div>
          </>
        ) : (
          cardBody
        )}
      </Card>
    </Link>
  );
}
