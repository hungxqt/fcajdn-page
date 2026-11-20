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
import type { AdminEmailView, ListResponse } from '../../types/api';

export function AdminNotificationsPage() {
  useDocumentTitle('Thông báo email');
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
      setActionMsg('Đã đưa email vào hàng đợi gửi lại.');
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
          <h1 className="page-title">Giám sát gửi email</h1>
          <p className="page-subtitle">
            Theo dõi trạng thái gửi email thông báo sự kiện, gửi email thủ công và gửi lại các email
            đã kết thúc.
          </p>
        </div>
        <Button size="sm" onClick={() => setManualModalOpen(true)}>
          <MailPlus size={14} aria-hidden="true" />
          Gửi email thủ công
        </Button>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label="Lọc trạng thái gửi email"
            className="select select-inline"
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="failed">Thất bại (failed)</option>
            <option value="pending">Đang chờ (pending)</option>
            <option value="sending">Đang gửi (sending)</option>
            <option value="sent">Đã gửi (sent)</option>
            <option value="skipped">Bỏ qua (skipped)</option>
          </select>

          <select
            aria-label="Lọc loại thông báo"
            className="select select-inline"
            value={notificationType}
            onChange={(e) => updateParam('notification_type', e.target.value)}
          >
            <option value="">Tất cả loại email</option>
            {EMAIL_NOTIFICATION_TYPES.map((type) => (
              <option key={type} value={type}>
                {emailNotificationTypeLabel(type)}
              </option>
            ))}
          </select>

          {eventIdFilter ? (
            <Button variant="secondary" size="sm" onClick={() => updateParam('event_id', '')}>
              Xóa bộ lọc sự kiện ({eventIdFilter.slice(0, 8)}...)
            </Button>
          ) : null}
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label="Đang tải nhật ký gửi email..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState title="Không có bản ghi email nào" />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0}>
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Người nhận</th>
                  <th scope="col">Loại</th>
                  <th scope="col">Sự kiện</th>
                  <th scope="col">Trạng thái</th>
                  <th scope="col">Số lần thử</th>
                  <th scope="col">Lỗi / Lý do bỏ qua</th>
                  <th scope="col">Thời gian</th>
                  <th scope="col">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((row) => (
                  <tr key={row.id}>
                    <td className="font-medium">{row.recipient_email}</td>
                    <td>
                      <span className="font-medium" title={row.notification_type}>
                        {emailNotificationTypeLabel(row.notification_type)}
                      </span>
                    </td>
                    <td className="text-xs cell-max-260">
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
                    <td>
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
                    <td className="tabular-nums">{row.attempts}</td>
                    <td className="text-xs cell-max-260">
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
                    <td className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(row.sent_at ?? row.failed_at ?? row.created_at)}
                    </td>
                    <td>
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
                          Gửi lại
                        </Button>
                      ) : (
                        '—'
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
