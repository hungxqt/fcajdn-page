import { Megaphone } from 'lucide-react';
import { announcementAudienceLabel, formatEventDateTime } from '../../lib/format';
import type { PageMeta, ParticipantAnnouncementView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Pagination } from '../ui/Pagination';
import { SafeMarkdown } from '../ui/SafeMarkdown';

export interface EventAnnouncementsTabProps {
  items: ParticipantAnnouncementView[];
  meta: PageMeta;
  loading: boolean;
  error: string | null;
  onPageChange: (nextPage: number) => void;
  onRetry?: () => void;
}

export function EventAnnouncementsTab({
  items,
  meta,
  loading,
  error,
  onPageChange,
  onRetry,
}: EventAnnouncementsTabProps) {
  if (loading && items.length === 0) {
    return (
      <Card>
        <p className="m-0 text-sm text-text-muted">Loading announcements…</p>
      </Card>
    );
  }

  if (error) {
    return (
      <Alert
        tone="destructive"
        title="Could not load announcements"
        action={
          onRetry ? (
            <Button variant="outline" size="sm" onClick={onRetry}>
              Retry
            </Button>
          ) : undefined
        }
      >
        {error}
      </Alert>
    );
  }

  if (items.length === 0) {
    return (
      <Card>
        <div className="flex items-start gap-3">
          <Megaphone size={18} aria-hidden="true" className="mt-1 text-text-subtle" />
          <div>
            <h3 className="m-0 text-base font-semibold text-text-strong">No announcements yet</h3>
            <p className="mt-1 mb-0 text-sm text-text-muted">
              Organizer updates for confirmed attendees and approved speakers will appear here.
            </p>
          </div>
        </div>
      </Card>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-4">
        {items.map((item) => (
          <Card key={item.id}>
            <article className="flex flex-col gap-3">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex flex-col gap-1">
                  <h3 className="m-0 text-base font-semibold text-text-strong">{item.subject}</h3>
                  <div className="flex flex-wrap items-center gap-2 text-xs text-text-subtle">
                    <span>From {item.author_name}</span>
                    <span aria-hidden="true">·</span>
                    <span>{formatEventDateTime(item.created_at)}</span>
                  </div>
                </div>
                <Badge tone="neutral">{announcementAudienceLabel(item.audience)}</Badge>
              </div>
              <SafeMarkdown content={item.body_markdown} />
            </article>
          </Card>
        ))}
      </div>

      <Pagination meta={meta} onPageChange={onPageChange} />
    </div>
  );
}
