import { Link } from 'react-router-dom';
import { Calendar, MapPin, Mic, Users } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatLocationLabel,
} from '../../lib/format';
import type { EventSummaryView } from '../../types/api';
import { Badge, Card } from '../ui/Card';
import { EventBannerImage } from './EventBannerImage';

export function EventCard({ event, to }: { event: EventSummaryView; to: string }) {
  const { t } = useI18n();
  const isFull = event.seats_remaining <= 0;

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
              {t('pub.card.speakerOpenBadge')}
            </Badge>
          ) : null}
        </div>

        <h2 className="card-title-event">
          {event.title}
        </h2>
      </div>

      <div className="flex flex-col gap-2 text-sm text-muted">
        <div className="flex items-start gap-2">
          <Calendar size={15} className="icon-inline-top" aria-hidden="true" />
          <span className="tabular-nums">
            {formatDateRange(event.starts_at, event.ends_at)}
          </span>
        </div>

        <div className="flex items-start gap-2">
          <MapPin size={15} className="icon-inline-top" aria-hidden="true" />
          <span>{formatLocationLabel(event.location)}</span>
        </div>

        <div className="flex items-center justify-between gap-2 pt-2 border-top-hairline">
          <span className="flex items-center gap-1 tabular-nums text-xs text-subtle">
            <Users size={14} aria-hidden="true" />
            {t('pub.card.confirmedRatio', {
              registered: event.registered_count,
              capacity: event.capacity,
            })}
          </span>
          <span className="text-xs font-medium tabular-nums">
            {isFull
              ? t('pub.card.full')
              : t('pub.card.seatsRemaining', { count: event.seats_remaining })}
          </span>
        </div>
      </div>
    </>
  );

  return (
    <Link to={to} className="full-card-link">
      <Card
        interactive
        className={
          event.banner
            ? 'event-card-with-banner flex flex-col h-full'
            : 'flex flex-col justify-between gap-4 h-full'
        }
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
