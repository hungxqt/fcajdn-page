import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { FilterX } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { getAdminAuditLogs } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  formatEventDateTime,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminAuditAction,
  AdminAuditLogView,
  AdminAuditTargetType,
  ListResponse,
} from '../../types/api';

const ADMIN_AUDIT_ACTIONS: ReadonlyArray<{ value: AdminAuditAction; label: string }> = [
  { value: 'user.role_changed', label: 'Đổi vai trò người dùng' },
  { value: 'user.suspended', label: 'Tạm khóa tài khoản' },
  { value: 'user.reactivated', label: 'Mở khóa tài khoản' },
  { value: 'user.verified_by_admin', label: 'Xác minh tài khoản thủ công' },
  { value: 'event.published', label: 'Công bố sự kiện' },
  { value: 'event.cancelled', label: 'Hủy sự kiện' },
  { value: 'event.draft_deleted', label: 'Xóa bản nháp sự kiện' },
  { value: 'waitlist.promoted', label: 'Chuyển từ danh sách chờ' },
  { value: 'policy.email_ownership_updated', label: 'Cập nhật chính sách sở hữu email' },
];

const AUDIT_ACTION_LABELS: Record<string, string> = Object.fromEntries(
  ADMIN_AUDIT_ACTIONS.map((item) => [item.value, item.label]),
);

const AUDIT_TARGET_TYPE_LABELS: Record<string, string> = {
  user: 'Người dùng',
  event: 'Sự kiện',
  registration: 'Đăng ký / Waitlist',
  policy: 'Chính sách hệ thống',
};

const UUID_REGEX = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function actionLabel(action: string): string {
  return AUDIT_ACTION_LABELS[action] ?? action;
}

function actionBadgeTone(action: string): 'ink' | 'neutral' | 'outline' | 'destructive' {
  switch (action) {
    case 'user.suspended':
    case 'event.cancelled':
    case 'event.draft_deleted':
      return 'destructive';
    case 'event.published':
    case 'user.verified_by_admin':
    case 'user.reactivated':
      return 'ink';
    default:
      return 'neutral';
  }
}

function targetTypeLabel(targetType: string): string {
  return AUDIT_TARGET_TYPE_LABELS[targetType] ?? targetType;
}

function targetHref(type: AdminAuditTargetType, id: string): string | null {
  switch (type) {
    case 'user':
      return `/admin/users/${encodeURIComponent(id)}`;
    case 'event':
      return `/admin/events/${encodeURIComponent(id)}`;
    case 'registration':
      return `/admin/registrations/${encodeURIComponent(id)}`;
    case 'policy':
      return '/admin/settings';
    default:
      return null;
  }
}

function formatMetadataEntries(metadata: Record<string, unknown>): Array<{ label: string; value: string }> {
  const entries: Array<{ label: string; value: string }> = [];
  for (const [key, val] of Object.entries(metadata)) {
    if (val === undefined || val === null) continue;
    if (key === 'from_role') {
      entries.push({ label: 'Vai trò cũ', value: String(val) });
    } else if (key === 'to_role') {
      entries.push({ label: 'Vai trò mới', value: String(val) });
    } else if (key === 'reason') {
      entries.push({ label: 'Lý do', value: String(val) });
    } else if (key === 'title') {
      entries.push({ label: 'Tiêu đề', value: String(val) });
    } else if (key === 'verification_audit_id') {
      entries.push({ label: 'Mã audit xác minh', value: String(val) });
    } else if (key === 'event_pid') {
      entries.push({ label: 'Mã sự kiện', value: String(val) });
    } else if (key === 'applicant_user_id') {
      entries.push({ label: 'Mã ứng viên', value: String(val) });
    } else if (key === 'override_fifo') {
      entries.push({ label: 'Bỏ qua FIFO', value: val === true ? 'Có' : 'Không' });
    } else if (key === 'promoted_mode') {
      entries.push({ label: 'Chế độ chuyển', value: String(val) });
    } else if (key === 'changes' && typeof val === 'object') {
      const changeMap = val as Record<string, { from?: boolean; to?: boolean }>;
      for (const [settingKey, diff] of Object.entries(changeMap)) {
        const settingName =
          settingKey === 'require_email_ownership_for_password_reset'
            ? 'Sở hữu email cho đặt lại mật khẩu'
            : settingKey === 'require_email_ownership_for_event_emails'
              ? 'Sở hữu email cho thông báo sự kiện'
              : settingKey;
        entries.push({
          label: settingName,
          value: `${diff?.from ? 'Bật' : 'Tắt'} → ${diff?.to ? 'Bật' : 'Tắt'}`,
        });
      }
    } else {
      entries.push({
        label: key,
        value: typeof val === 'object' ? JSON.stringify(val) : String(val),
      });
    }
  }
  return entries;
}

export function AdminAuditLogsPage() {
  useDocumentTitle('Nhật ký quản trị');
  const [searchParams, setSearchParams] = useSearchParams();
  const actionParam = searchParams.get('action') || '';
  const targetTypeParam = searchParams.get('target_type') || '';
  const actorIdParam = searchParams.get('actor_id') || '';
  const targetIdParam = searchParams.get('target_id') || '';
  const fromParam = searchParams.get('from') || '';
  const toParam = searchParams.get('to') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [actorInput, setActorInput] = useState(actorIdParam);
  const [targetInput, setTargetInput] = useState(targetIdParam);
  const [fromInput, setFromInput] = useState(() =>
    fromParam ? toDatetimeLocalValue(fromParam, DEFAULT_DISPLAY_TIME_ZONE) : '',
  );
  const [toInput, setToInput] = useState(() =>
    toParam ? toDatetimeLocalValue(toParam, DEFAULT_DISPLAY_TIME_ZONE) : '',
  );

  const [result, setResult] = useState<ListResponse<AdminAuditLogView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const nextActor = actorInput.trim();
      const nextTarget = targetInput.trim();
      const shouldUpdateActor =
        nextActor !== actorIdParam && (nextActor === '' || UUID_REGEX.test(nextActor));
      const shouldUpdateTarget =
        nextTarget !== targetIdParam && (nextTarget === '' || UUID_REGEX.test(nextTarget));
      if (!shouldUpdateActor && !shouldUpdateTarget) return;

      const next = new URLSearchParams(searchParams);
      if (shouldUpdateActor) {
        if (nextActor) next.set('actor_id', nextActor);
        else next.delete('actor_id');
      }
      if (shouldUpdateTarget) {
        if (nextTarget) next.set('target_id', nextTarget);
        else next.delete('target_id');
      }
      next.set('page', '1');
      setSearchParams(next, { replace: true });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [actorInput, targetInput, actorIdParam, targetIdParam, searchParams, setSearchParams]);

  useEffect(() => {
    const controller = new AbortController();

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return getAdminAuditLogs(
          {
            action: actionParam || undefined,
            target_type: targetTypeParam || undefined,
            actor_id: actorIdParam || undefined,
            target_id: targetIdParam || undefined,
            from: fromParam || undefined,
            to: toParam || undefined,
            page,
            page_size: 25,
          },
          controller.signal,
        );
      })
      .then((res) => {
        if (res && !controller.signal.aborted) {
          setResult(res);
        }
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setErrorMsg(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });

    return () => controller.abort();
  }, [actionParam, targetTypeParam, actorIdParam, targetIdParam, fromParam, toParam, page]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  const handleDateChange = (key: 'from' | 'to', localValue: string) => {
    if (key === 'from') setFromInput(localValue);
    else setToInput(localValue);

    if (!localValue) {
      updateParam(key, '');
      return;
    }
    const iso = toIsoUtcOrNull(localValue, DEFAULT_DISPLAY_TIME_ZONE);
    if (iso) {
      updateParam(key, iso);
    }
  };

  const handleApplyFormSubmit = (e: FormEvent) => {
    e.preventDefault();
    const next = new URLSearchParams(searchParams);
    const cleanActor = actorInput.trim();
    const cleanTarget = targetInput.trim();

    if (cleanActor) next.set('actor_id', cleanActor);
    else next.delete('actor_id');

    if (cleanTarget) next.set('target_id', cleanTarget);
    else next.delete('target_id');

    if (fromInput) {
      const fromIso = toIsoUtcOrNull(fromInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (fromIso) next.set('from', fromIso);
    } else {
      next.delete('from');
    }

    if (toInput) {
      const toIso = toIsoUtcOrNull(toInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (toIso) next.set('to', toIso);
    } else {
      next.delete('to');
    }

    next.set('page', '1');
    setSearchParams(next);
  };

  const handleClearFilters = () => {
    setActorInput('');
    setTargetInput('');
    setFromInput('');
    setToInput('');
    setSearchParams({});
  };

  const hasFilters = Boolean(
    actionParam || targetTypeParam || actorIdParam || targetIdParam || fromParam || toParam,
  );

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">Nhật ký quản trị</h1>
          <p className="page-subtitle">
            Lịch sử bất biến các thao tác quản trị quan trọng về người dùng, sự kiện, danh sách chờ
            và chính sách hệ thống.
          </p>
        </div>
        {result ? (
          <div className="text-sm text-muted tabular-nums" aria-live="polite">
            Tổng cộng: <strong className="text-primary">{result.meta.total_items}</strong> bản ghi
          </div>
        ) : null}
      </div>

      <Card compact>
        <div role="search">
          <form className="flex flex-col gap-3" onSubmit={handleApplyFormSubmit}>
            <div className="filter-grid-compact">
              <div className="field">
                <label className="field-label" htmlFor="audit-filter-action">
                  Hành động
                </label>
                <select
                  id="audit-filter-action"
                  aria-label="Lọc hành động"
                  className="select"
                  value={actionParam}
                  onChange={(e) => updateParam('action', e.target.value)}
                >
                  <option value="">Tất cả hành động</option>
                  {ADMIN_AUDIT_ACTIONS.map((item) => (
                    <option key={item.value} value={item.value}>
                      {item.label}
                    </option>
                  ))}
                </select>
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-target-type">
                  Loại đối tượng
                </label>
                <select
                  id="audit-filter-target-type"
                  aria-label="Lọc loại đối tượng"
                  className="select"
                  value={targetTypeParam}
                  onChange={(e) => updateParam('target_type', e.target.value)}
                >
                  <option value="">Tất cả đối tượng</option>
                  <option value="user">Người dùng</option>
                  <option value="event">Sự kiện</option>
                  <option value="registration">Đăng ký / Waitlist</option>
                  <option value="policy">Chính sách hệ thống</option>
                </select>
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-actor-id">
                  Mã quản trị viên (Actor UUID)
                </label>
                <input
                  id="audit-filter-actor-id"
                  type="text"
                  aria-label="Lọc mã quản trị viên"
                  className="input font-mono"
                  autoCorrect="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  placeholder="UUID quản trị viên..."
                  value={actorInput}
                  onChange={(e) => setActorInput(e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-target-id">
                  Mã đối tượng (Target UUID)
                </label>
                <input
                  id="audit-filter-target-id"
                  type="text"
                  aria-label="Lọc mã đối tượng"
                  className="input font-mono"
                  autoCorrect="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  placeholder="UUID đối tượng..."
                  value={targetInput}
                  onChange={(e) => setTargetInput(e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-from">
                  Từ thời điểm
                </label>
                <input
                  id="audit-filter-from"
                  type="datetime-local"
                  step="any"
                  aria-label="Từ thời điểm"
                  className="input"
                  value={fromInput}
                  onChange={(e) => handleDateChange('from', e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-to">
                  Đến thời điểm
                </label>
                <input
                  id="audit-filter-to"
                  type="datetime-local"
                  step="any"
                  aria-label="Đến thời điểm"
                  className="input"
                  value={toInput}
                  onChange={(e) => handleDateChange('to', e.target.value)}
                />
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 flex-wrap">
              {hasFilters || actorInput || targetInput || fromInput || toInput ? (
                <Button type="button" variant="secondary" size="sm" onClick={handleClearFilters}>
                  <FilterX size={14} aria-hidden="true" />
                  Xóa bộ lọc
                </Button>
              ) : null}
              <Button type="submit" variant="outline" size="sm">
                Áp dụng bộ lọc
              </Button>
            </div>
          </form>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label="Đang tải nhật ký quản trị..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Chưa có bản ghi nhật ký phù hợp"
          description={
            hasFilters
              ? 'Thử điều chỉnh bộ lọc hành động, đối tượng hoặc khoảng thời gian.'
              : 'Các thay đổi quản trị quan trọng sẽ được ghi nhận tự động tại đây.'
          }
          action={
            hasFilters ? (
              <Button variant="outline" onClick={handleClearFilters}>
                Xóa bộ lọc
              </Button>
            ) : undefined
          }
        />
      ) : (
        <>
          <div
            className="table-wrap"
            tabIndex={0}
            role="region"
            aria-label="Bảng nhật ký quản trị"
          >
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Thời gian</th>
                  <th scope="col">Quản trị viên</th>
                  <th scope="col">Hành động</th>
                  <th scope="col">Đối tượng</th>
                  <th scope="col">Chi tiết</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((row) => {
                  const linkTo = row.target.exists
                    ? targetHref(row.target.type, row.target.id)
                    : null;
                  const metaEntries = formatMetadataEntries(row.metadata);
                  const isOverrideFifo = row.metadata?.override_fifo === true;

                  return (
                    <tr key={row.id}>
                      <td className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(row.created_at)}
                      </td>
                      <td>
                        <Link
                          to={`/admin/users/${encodeURIComponent(row.actor.id)}`}
                          className="font-medium link-underline"
                        >
                          {row.actor.name}
                        </Link>
                        <div className="text-xs text-subtle font-mono">
                          {row.actor.id.slice(0, 8)}
                        </div>
                      </td>
                      <td>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={actionBadgeTone(row.action)}>
                            {actionLabel(row.action)}
                          </Badge>
                          {isOverrideFifo ? (
                            <Badge tone="outline" className="badge-warning">
                              Bỏ qua FIFO
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td>
                        <div className="text-xs text-subtle">
                          {targetTypeLabel(row.target.type)}
                        </div>
                        {linkTo ? (
                          <Link to={linkTo} className="font-medium link-underline">
                            {row.target.display_name}
                          </Link>
                        ) : (
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="font-medium">{row.target.display_name}</span>
                            {!row.target.exists ? (
                              <Badge tone="outline">Bản nháp đã xóa</Badge>
                            ) : null}
                          </div>
                        )}
                      </td>
                      <td className="cell-max-280">
                        {metaEntries.length > 0 ? (
                          <ul className="audit-meta-list">
                            {metaEntries.map((entry, idx) => (
                              <li key={`${row.id}-m-${idx}`}>
                                <span className="text-subtle">{entry.label}:</span>{' '}
                                <span className="pre-wrap-break">{entry.value}</span>
                              </li>
                            ))}
                          </ul>
                        ) : (
                          <span className="text-xs text-subtle">—</span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={(p) => updateParam('page', String(p))} />
        </>
      )}
    </div>
  );
}
