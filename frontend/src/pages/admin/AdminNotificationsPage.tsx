import { useCallback, useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { MailPlus, RotateCw } from 'lucide-react';
import { ManualEmailModal } from '../../components/admin/ManualEmailModal';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch, resendAdminEmailNotification } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  EMAIL_NOTIFICATION_TYPES,
  emailNotificationTypeLabel,
  emailSkippedReasonLabel,
  formatEventDateTime,
} from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type { AdminEmailView, ListResponse } from '../../types/api';

export function AdminNotificationsPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.adminNotifications'));
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'all';
  const notificationType = searchParams.get('notification_type') || '';
  const eventIdFilter = searchParams.get('event_id') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<AdminEmailView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [retryingId, setRetryingId] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);
  const [manualModalOpen, setManualModalOpen] = useState(false);

  const loadEmails = useCallback(async () => {
    await Promise.resolve();
    setLoading(true);
    setErrorMsg(null);
    try {
      const res = await apiFetch<ListResponse<AdminEmailView>>(
        '/api/v1/admin/email-notifications',
        {
          query: {
            status,
            notification_type: notificationType || undefined,
            event_id: eventIdFilter || undefined,
            sort: '-created_at',
            page,
            page_size: 20,
          },
        },
      );
      setResult(res);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [status, notificationType, eventIdFilter, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEmails();
    });
    return () => {
      active = false;
    };
  }, [loadEmails]);

  const handleRetry = async (id: string) => {
    setRetryingId(id);
    setErrorMsg(null);
    setActionMsg(null);
    try {
      await resendAdminEmailNotification(id);
      setActionMsg(t('admin.notifications.page.requeuedMsg'));
      await loadEmails();
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRetryingId(null);
    }
  };

  const updateParam = (key: string, val: string) => {
    const next = new URLSearchParams(searchParams);
    if (val) next.set(key, val);
    else next.delete(key);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  const matchedFilteredEvent = eventIdFilter
    ? result?.data.find((row) => row.event?.id === eventIdFilter)?.event ?? null
    : null;

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="page-title">{t('admin.notifications.page.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.notifications.page.pageSubtitle')}</p>
        </div>
        <Button size="sm" onClick={() => setManualModalOpen(true)}>
          <MailPlus size={14} aria-hidden="true" />
          {t('admin.notifications.page.manualBtn')}
        </Button>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label={t('admin.notifications.page.statusAria')}
            className="select select-inline"
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="all">{t('admin.notifications.page.statusAll')}</option>
            <option value="failed">{t('admin.notifications.page.statusFailed')}</option>
            <option value="pending">{t('admin.notifications.page.statusPending')}</option>
            <option value="sending">{t('admin.notifications.page.statusSending')}</option>
            <option value="sent">{t('admin.notifications.page.statusSent')}</option>
            <option value="skipped">{t('admin.notifications.page.statusSkipped')}</option>
          </select>

          <select
            aria-label={t('admin.notifications.page.typeAria')}
            className="select select-inline"
            value={notificationType}
            onChange={(e) => updateParam('notification_type', e.target.value)}
          >
            <option value="">{t('admin.notifications.page.typeAll')}</option>
            {EMAIL_NOTIFICATION_TYPES.map((type) => (
              <option key={type} value={type}>
                {emailNotificationTypeLabel(type)}
              </option>
            ))}
          </select>

          {eventIdFilter ? (
            <Button variant="secondary" size="sm" onClick={() => updateParam('event_id', '')}>
              {t('admin.notifications.page.clearEventFilterBtn', {
                prefix: eventIdFilter.slice(0, 8),
              })}
            </Button>
          ) : null}
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label={t('admin.notifications.page.loading')} />
      ) : !result || result.data.length === 0 ? (
        <EmptyState title={t('admin.notifications.page.emptyTitle')} />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.adminNotifications')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.recipient')}</th>
                  <th scope="col">{t('tables.cols.type')}</th>
                  <th scope="col">{t('tables.cols.event')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.attempts')}</th>
                  <th scope="col">{t('tables.cols.errorOrSkip')}</th>
                  <th scope="col">{t('tables.cols.time')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((row) => (
                  <tr key={row.id}>
                    <td data-label={t('tables.cols.recipient')} className="font-medium">{row.recipient_email}</td>
                    <td data-label={t('tables.cols.type')}>
                      <span className="font-medium" title={row.notification_type}>
                        {emailNotificationTypeLabel(row.notification_type)}
                      </span>
                    </td>
                    <td data-label={t('tables.cols.event')} className="text-xs cell-max-260">
                      {row.event ? (
                        <Link
                          to={`/admin/events/${encodeURIComponent(row.event.id)}`}
                          className="link-underline font-medium"
                        >
                          {row.event.title}
                        </Link>
                      ) : (
                        <span className="text-subtle">—</span>
                      )}
                    </td>
                    <td data-label={t('tables.cols.status')}>
                      <Badge
                        tone={
                          row.status === 'sent'
                            ? 'ink'
                            : row.status === 'failed'
                              ? 'destructive'
                              : 'neutral'
                        }
                      >
                        {row.status}
                      </Badge>
                    </td>
                    <td data-label={t('tables.cols.attempts')} className="tabular-nums">{row.attempts}</td>
                    <td data-label={t('tables.cols.errorOrSkip')} className="text-xs cell-max-260">
                      {row.skipped_reason || row.last_error_code || row.last_error ? (
                        <div className="flex flex-col gap-1">
                          {row.skipped_reason ? (
                            <Badge tone="neutral">
                              {emailSkippedReasonLabel(row.skipped_reason) ?? row.skipped_reason}
                            </Badge>
                          ) : null}
                          {row.last_error_code ? (
                            <Badge tone="outline" className="font-mono">
                              {row.last_error_code}
                            </Badge>
                          ) : null}
                          {row.last_error ? (
                            <span className="text-destructive">{row.last_error}</span>
                          ) : null}
                        </div>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td data-label={t('tables.cols.time')} className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(row.sent_at ?? row.failed_at ?? row.created_at)}
                    </td>
                    <td data-label={t('tables.cols.actions')}>
                      {row.status === 'failed' ||
                      row.status === 'sent' ||
                      row.status === 'skipped' ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={retryingId === row.id}
                          onClick={() => void handleRetry(row.id)}
                        >
                          <RotateCw size={13} aria-hidden="true" />
                          {t('admin.notifications.page.resendBtn')}
                        </Button>
                      ) : (
                        t('common.emptyDash')
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={(p) => updateParam('page', String(p))} />
        </>
      )}

      <ManualEmailModal
        open={manualModalOpen}
        onClose={() => setManualModalOpen(false)}
        onDispatched={() => void loadEmails()}
        initialEvent={
          matchedFilteredEvent
            ? { id: matchedFilteredEvent.id, title: matchedFilteredEvent.title }
            : null
        }
      />
    </div>
  );
}
