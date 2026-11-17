import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { X } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { ApiError, apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  computeEffectiveRegistrationStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  AdminRegistrationView,
  ListResponse,
  RegistrationStatus,
} from '../../types/api';

const VALID_STATUSES: RegistrationStatus[] = [
  'waitlisted',
  'pending',
  'registered',
  'rejected',
  'cancelled',
];

function normalizeStatusParam(raw: string | null): RegistrationStatus {
  if (raw && VALID_STATUSES.includes(raw as RegistrationStatus)) {
    return raw as RegistrationStatus;
  }
  return 'pending';
}

export function AdminRegistrationsQueuePage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const eventIdParam = searchParams.get('event_id') || '';
  const status = normalizeStatusParam(searchParams.get('status'));
  const sort = searchParams.get('sort') === '-applied_at' ? '-applied_at' : 'applied_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<AdminRegistrationView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approvingId, setApprovingId] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const reqIdRef = useRef(0);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<ListResponse<AdminRegistrationView>>(
        '/api/v1/admin/registrations',
        {
          query: {
            ...(eventIdParam ? { event_id: eventIdParam } : {}),
            status,
            sort,
            page,
            page_size: 20,
          },
        },
      );
      if (reqId !== reqIdRef.current) return;
      setResult(res);
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [eventIdParam, status, sort, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const updateParam = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    for (const [key, val] of Object.entries(patch)) {
      if (!val) {
        next.delete(key);
      } else {
        next.set(key, val);
      }
    }
    if (!('page' in patch)) {
      next.set('page', '1');
    }
    setSearchParams(next);
  };

  const handleQuickApprove = async (item: AdminRegistrationView) => {
    setApprovingId(item.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(item.id)}/approve`,
        {
          method: 'POST',
          body: {},
        },
      );
      setActionSuccess(
        `Đã phê duyệt đơn tham dự của ${item.applicant.name} cho sự kiện "${item.event.title}".`,
      );
      await load();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && (err.status === 409 || err.status === 404)) {
        await load();
      }
    } finally {
      setApprovingId(null);
    }
  };

  const filteredEventTitle = eventIdParam
    ? result?.data.find((item) => item.event.id === eventIdParam)?.event.title
    : undefined;

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header">
        <div>
          <h1 className="page-title">Hàng chờ duyệt tham dự</h1>
          <p className="page-subtitle">
            Xem xét lý do tham gia và phê duyệt hoặc từ chối đơn đăng ký tham dự sự kiện. Đơn chờ
            duyệt chưa giữ chỗ cho tới khi được phê duyệt.
          </p>
        </div>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-3">
            <select
              aria-label="Lọc trạng thái đơn đăng ký"
              className="select"
              style={{ width: 'auto', minWidth: 190 }}
              value={status}
              onChange={(e) => updateParam({ status: e.target.value })}
            >
              <option value="waitlisted">Danh sách chờ</option>
              <option value="pending">Chờ duyệt</option>
              <option value="registered">Đã được duyệt</option>
              <option value="rejected">Bị từ chối</option>
              <option value="cancelled">Đã hủy</option>
            </select>

            <select
              aria-label="Sắp xếp đơn đăng ký"
              className="select"
              style={{ width: 'auto', minWidth: 200 }}
              value={sort}
              onChange={(e) => updateParam({ sort: e.target.value })}
            >
              <option value="applied_at">Nộp sớm nhất trước</option>
              <option value="-applied_at">Nộp gần nhất trước</option>
            </select>

            {eventIdParam ? (
              <div className="flex items-center gap-2">
                <Badge tone="neutral">
                  Sự kiện: {filteredEventTitle || eventIdParam}
                </Badge>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => updateParam({ event_id: null })}
                >
                  <X size={13} />
                  <span>Xóa lọc sự kiện</span>
                </Button>
              </div>
            ) : null}
          </div>

          <span className="text-xs text-muted tabular-nums">
            {result ? `${result.meta.total_items} đơn` : ''}
          </span>
        </div>
      </Card>

      {loading && !result ? (
        <LoadingState label="Đang tải hàng chờ duyệt tham dự..." />
      ) : loadError ? (
        <Alert
          tone="destructive"
          title="Không tải được hàng chờ duyệt"
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              Thử lại
            </Button>
          }
        >
          {loadError}
        </Alert>
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={
            status === 'pending'
              ? 'Không có đơn đăng ký chờ duyệt'
              : 'Không có đơn đăng ký nào trong mục này'
          }
          description="Khi có người dùng nộp đơn hoặc bộ lọc thay đổi, danh sách sẽ hiển thị tại đây."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Người nộp</th>
                  <th>Sự kiện &amp; Sức chứa</th>
                  <th>Lý do tham gia</th>
                  <th>Thời gian nộp</th>
                  <th>Trạng thái</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((item) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    item.status,
                    item.event.status,
                    item.event.starts_at,
                    item.effective_status,
                  );
                  const blockedMsg = approveBlockedReasonLabel(item.review.approve_blocked_reason);
                  const rawReason = item.application?.reason?.trim();
                  const reasonChars = rawReason ? Array.from(rawReason) : [];
                  const reasonPreview =
                    reasonChars.length > 100
                      ? `${reasonChars.slice(0, 100).join('')}…`
                      : rawReason;
                  const canQuickApproveRow =
                    item.status === 'pending' && item.event.status === 'published';

                  return (
                    <tr key={item.id}>
                      <td>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-muted">{item.applicant.email}</div>
                        {item.applicant.status !== 'active' ? (
                          <div className="mt-1">
                            <Badge tone="destructive">Tài khoản bị khóa</Badge>
                          </div>
                        ) : null}
                      </td>
                      <td>
                        <Link
                          to={`/admin/events/${item.event.id}`}
                          className="font-medium underline"
                        >
                          {item.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          Đã duyệt: {item.event.registered_count}/{item.event.capacity} · Còn{' '}
                          {item.event.seats_remaining} chỗ
                        </div>
                      </td>
                      <td className="text-xs text-muted" style={{ maxWidth: 280 }}>
                        {reasonPreview || 'Đăng ký trực tiếp (phiên bản trước)'}
                      </td>
                      <td className="text-xs text-muted tabular-nums">
                        {formatEventDateTime(item.applied_at)}
                      </td>
                      <td>
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status)}
                        </Badge>
                      </td>
                      <td>
                        <div className="flex flex-col gap-2" style={{ minWidth: 150 }}>
                          <div className="flex flex-wrap items-center gap-2">
                            {canQuickApproveRow ? (
                              <Button
                                size="sm"
                                variant="primary"
                                disabled={!item.review.can_approve || approvingId !== null}
                                loading={approvingId === item.id}
                                title={blockedMsg ?? undefined}
                                onClick={() => handleQuickApprove(item)}
                              >
                                Duyệt nhanh
                              </Button>
                            ) : null}
                            <Link
                              to={`/admin/registrations/${item.id}`}
                              className="btn btn-outline btn-sm"
                            >
                              Xem &amp; xử lý
                            </Link>
                          </div>
                          {canQuickApproveRow && !item.review.can_approve && blockedMsg ? (
                            <span className="text-xs text-muted">{blockedMsg}</span>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination
            meta={result.meta}
            onPageChange={(nextPage) => updateParam({ page: String(nextPage) })}
          />
        </>
      )}
    </div>
  );
}
