import { Calendar, ExternalLink, MapPin } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatLocationLabel,
} from '../../lib/format';
import type { EventView, ViewerParticipationView } from '../../types/api';
import { Badge, Card } from '../ui/Card';
import { EventBannerImage } from './EventBannerImage';

interface EventHeroCardProps {
  event: EventView;
  hasConfirmedAttendee: boolean;
  participation: ViewerParticipationView | null;
}

/** Renders the event hero banner, status badges, title, schedule, location, and authorized join link. */
export function EventHeroCard({
  event,
  hasConfirmedAttendee,
  participation,
}: EventHeroCardProps) {
  const { t } = useI18n();
  const canSeeOnlineUrl =
    Boolean(event.location.online_url) &&
    (Boolean(event.viewer?.can_manage) ||
      hasConfirmedAttendee ||
      (participation?.type === 'speaker' && participation.status === 'approved'));

  return (
    <Card className={event.banner ? 'event-hero-with-banner' : ''}>
      {event.banner ? (
        <EventBannerImage
          banner={event.banner}
          eventTitle={event.title}
          eventStatus={event.status}
          priority="high"
        />
      ) : null}
      <div className={event.banner ? 'event-hero-body' : ''}>
        <div className="flex items-center gap-2 flex-wrap">
          <Badge tone={eventStatusBadgeTone(event.status)}>
            {eventStatusLabel(event.status)}
          </Badge>
          {event.speaker_application_window.is_open ? (
            <Badge tone="outline">{t('pub.detail.speakerOpenBadge')}</Badge>
          ) : null}
        </div>

        <h1 className="page-title mt-4">{event.title}</h1>

        <div className="flex flex-col gap-2 mt-4 text-sm text-muted">
          <div className="flex items-start gap-2">
            <Calendar size={16} className="icon-inline-top" aria-hidden="true" />
            <span className="tabular-nums">
              {formatDateRange(event.starts_at, event.ends_at)}
            </span>
          </div>
          <div className="flex items-start gap-2">
            <MapPin size={16} className="icon-inline-top" aria-hidden="true" />
            <span>{formatLocationLabel(event.location)}</span>
          </div>
          {canSeeOnlineUrl && event.location.online_url ? (
            <div className="flex items-center gap-2">
              <ExternalLink size={16} className="shrink-0" aria-hidden="true" />
              <a
                href={event.location.online_url}
                target="_blank"
                rel="noopener noreferrer"
                className="link-underline font-medium"
              >
                {t('pub.detail.onlineUrlLabel')}
              </a>
            </div>
          ) : null}
        </div>
      </div>
    </Card>
  );
}
