import { useCallback, useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { RotateCw } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { AdminEmailView, ListResponse } from '../../types/api';

export function AdminNotificationsPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'all';
  const eventIdFilter = searchParams.get('event_id') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<AdminEmailView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [retryingId, setRetryingId] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  const loadEmails = useCallback(async () => {
    await Promise.resolve();
    setLoading(true);
    setErrorMsg(null);
    try {
      const res = await apiFetch<ListResponse<AdminEmailView>>(
        '/api/v1/admin/email-notifications',
        {
          query: {
            status: status === 'all' ? undefined : status,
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
  }, [status, eventIdFilter, page]);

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
      await apiFetch(`/api/v1/admin/email-notifications/${encodeURIComponent(id)}/retry`, {
        method: 'POST',
      });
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

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="page-title">Giám sát gửi email</h1>
        <p className="page-subtitle">
          Theo dõi trạng thái gửi email thông báo sự kiện và thử gửi lại các email thất bại.
        </p>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label="Lọc trạng thái gửi email"
            className="select"
            style={{ width: 'auto', minWidth: 180 }}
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
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Người nhận</th>
                  <th>Loại</th>
                  <th>Trạng thái</th>
                  <th>Số lần thử</th>
                  <th>Lỗi gần nhất</th>
                  <th>Thời gian</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((row) => (
                  <tr key={row.id}>
                    <td className="font-medium">{row.recipient_email}</td>
                    <td>{row.notification_type}</td>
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
                    <td className="text-xs text-destructive" style={{ maxWidth: 260 }}>
                      {row.last_error || '—'}
                    </td>
                    <td className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(row.sent_at || row.created_at)}
                    </td>
                    <td>
                      {row.status === 'failed' ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={retryingId === row.id}
                          onClick={() => handleRetry(row.id)}
                        >
                          <RotateCw size={13} />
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
    </div>
  );
}
