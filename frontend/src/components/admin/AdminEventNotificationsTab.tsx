import { Link } from 'react-router-dom';
import { MailPlus } from 'lucide-react';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { useI18n } from '../../i18n/I18nContext';
import type { EventView, NotificationSummaryView } from '../../types/api';

export function AdminEventNotificationsTab({
  event,
  notifSummary,
  onOpenManualEmail,
}: {
  event: EventView;
  notifSummary: NotificationSummaryView | null;
  onOpenManualEmail: () => void;
}) {
  const { t } = useI18n();
  return (
    <Card>
      <h2 className="section-title">{t('admin.events.notificationsTab.heading')}</h2>
      {notifSummary ? (
        <div className="grid-4 mt-3">
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.notificationsTab.outboxStatus')}</div>
            <div className="stat-value stat-value-sm">
              {notifSummary.outbox_status ?? t('admin.events.notificationsTab.notTriggered')}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.notificationsTab.totalRecipients')}</div>
            <div className="stat-value">{notifSummary.total}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.notificationsTab.sentCount')}</div>
            <div className="stat-value">{notifSummary.sent}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.notificationsTab.failedSkipped')}</div>
            <div className="stat-value">
              {notifSummary.failed} / {notifSummary.skipped}
            </div>
          </div>
        </div>
      ) : (
        <p className="text-muted m-0">{t('admin.events.notificationsTab.draftEmpty')}</p>
      )}
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <Button size="sm" onClick={onOpenManualEmail}>
          <MailPlus size={14} aria-hidden="true" />
          {t('admin.events.notificationsTab.manualBtn')}
        </Button>
        <Link to={`/admin/notifications?event_id=${event.id}`} className="btn btn-outline btn-sm">
          {t('admin.events.notificationsTab.viewFullLink')}
        </Link>
      </div>
    </Card>
  );
}
