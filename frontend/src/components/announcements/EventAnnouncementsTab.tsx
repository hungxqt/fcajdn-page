import { Megaphone } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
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
  const { t } = useI18n();

  if (loading && items.length === 0) {
    return (
      <Card>
        <p className="text-sm text-muted m-0">{t('pub.announcements.loading')}</p>
      </Card>
    );
  }

  if (error) {
    return (
      <Alert
        tone="destructive"
        title={t('pub.announcements.loadErrorTitle')}
        action={
          onRetry ? (
            <Button variant="outline" size="sm" onClick={onRetry}>
              {t('common.retry')}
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
          <Megaphone size={18} aria-hidden="true" className="text-subtle mt-1" />
          <div>
            <h3 className="empty-state-title m-0">{t('pub.announcements.emptyTitle')}</h3>
            <p className="text-sm text-muted mt-1 mb-0">
              {t('pub.announcements.emptyDesc')}
            </p>
          </div>
        </div>
      </Card>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="announcement-card-list">
        {items.map((item) => (
          <Card key={item.id}>
            <article className="flex flex-col gap-3">
              <div className="announcement-card-header">
                <div className="flex flex-col gap-1">
                  <h3 className="m-0 text-base font-semibold">{item.subject}</h3>
                  <div className="announcement-meta-row">
                    <span>{t('pub.announcements.authorPrefix', { name: item.author_name })}</span>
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
