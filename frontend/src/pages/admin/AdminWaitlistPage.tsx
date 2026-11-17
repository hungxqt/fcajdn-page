import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { Pagination } from '../../components/ui/Pagination';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  formatEventDateTime,
  PROMOTION_NOTICE,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  AdminRegistrationView,
  ListResponse,
  PromoteNextResult,
  WaitlistItemView,
} from '../../types/api';

type Dialog =
  | { kind: 'override'; item: WaitlistItemView }
  | { kind: 'reject'; item: WaitlistItemView }
  | null;

/**
 * v1.7 Admin waiting list (API-66 list, API-67 promote, API-68 promote-next, API-69 reject).
 * Promotion only moves an entry to "awaiting review"; it never confirms a seat (D17).
 */
export function AdminWaitlistPage() {
  const { user } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventId = searchParams.get('event_id') || '';
  const sourceType = searchParams.get('source_type') || '';
  const applicantStatus = searchParams.get('applicant_status') || '';
  const q = searchParams.get('q') || '';
  const sort = searchParams.get('sort') === '-waitlisted_at' ? '-waitlisted_at' : 'waitlisted_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<WaitlistItemView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [dialogText, setDialogText] = useState('');
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [searchDraft, setSearchDraft] = useState(q);
  const [batchCount, setBatchCount] = useState('1');
  const reqIdRef = useRef(0);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<ListResponse<WaitlistItemView>>('/api/v1/admin/waitlist', {
        query: {
          ...(eventId ? { event_id: eventId } : {}),
          ...(sourceType ? { source_type: sourceType } : {}),
          ...(applicantStatus ? { applicant_status: applicantStatus } : {}),
          ...(q ? { q } : {}),
          sort,
          page,
          page_size: 20,
        },
      });
      if (reqId === reqIdRef.current) setResult(res);
    } catch (err) {
      if (reqId === reqIdRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, [eventId, sourceType, applicantStatus, q, sort, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const setParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.delete('page');
    setSearchParams(next);
  };

  const promote = async (item: WaitlistItemView, overrideReason?: string) => {
    setBusyId(item.id);
    setActionError(null);
    setSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/waitlist/${encodeURIComponent(item.id)}/promote`,
        {
          method: 'POST',
          body: overrideReason
            ? { override_fifo: true, override_reason: overrideReason }
            : {},
        },
      );
      setDialog(null);
      setSuccess(
        `Đã chuyển ${item.user.name} sang chờ duyệt. Hãy duyệt đơn ở mục Duyệt tham dự — suất chưa được xác nhận.`,
      );
      await load();
    } catch (err) {
      if (dialog) {
        const fields = extractFieldErrors(err);
        setDialogError(fields.override_reason ?? getFriendlyErrorMessage(err));
      } else {
        setActionError(getFriendlyErrorMessage(err));
        if (err instanceof ApiError && err.status === 409) await load();
      }
    } finally {
      setBusyId(null);
    }
  };

  const reject = async (item: WaitlistItemView, note: string) => {
    setBusyId(item.id);
    setDialogError(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/waitlist/${encodeURIComponent(item.id)}/reject`,
        { method: 'POST', body: { review_note: note } },
      );
      setDialog(null);
      setSuccess(`Đã từ chối mục danh sách chờ của ${item.user.name}.`);
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setDialogError(fields.review_note ?? getFriendlyErrorMessage(err));
    } finally {
      setBusyId(null);
    }
  };

  const promoteNext = async (e: FormEvent) => {
    e.preventDefault();
    if (!eventId) return;
    const count = Number(batchCount);
    if (!Number.isInteger(count) || count < 1 || count > 50) {
      setActionError('Số lượng cần là số nguyên từ 1 đến 50.');
      return;
    }
    setBusyId('batch');
    setActionError(null);
    setSuccess(null);
    try {
      const res = await apiFetch<PromoteNextResult>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/waitlist/promote-next`,
        { method: 'POST', body: { count } },
      );
      setSuccess(
        `Đã chuyển ${res.promoted_count} người sang chờ duyệt theo thứ tự FIFO; còn ${res.remaining_eligible_waitlist_count} người đủ điều kiện đang chờ.`,
      );
      await load();
    } catch (err) {
      // promote-next is not idempotent: never auto-retry, reload the queue instead.
      setActionError(getFriendlyErrorMessage(err));
      await load();
    } finally {
      setBusyId(null);
    }
  };

  const openDialog = (next: Dialog) => {
    setDialog(next);
    setDialogText('');
    setDialogError(null);
  };

  const submitDialog = async (e: FormEvent) => {
    e.preventDefault();
    if (!dialog) return;
    const text = dialogText.trim();
    if (dialog.kind === 'override') {
      if (text.length < 1 || text.length > 500) {
        setDialogError('Vui lòng nhập lý do ưu tiên ngoại lệ (1 đến 500 ký tự).');
        return;
      }
      await promote(dialog.item, text);
    } else {
      if (text.length < 1 || text.length > 1000) {
        setDialogError('Vui lòng nhập lý do từ chối (1 đến 1000 ký tự).');
        return;
      }
      await reject(dialog.item, text);
    }
  };

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="page-title">Danh sách chờ</h1>
        <p className="page-subtitle">
          Thứ tự FIFO theo thời điểm vào danh sách chờ. {PROMOTION_NOTICE}
        </p>
      </div>

      <Card>
        <form
          className="grid-3"
          onSubmit={(e) => {
            e.preventDefault();
            setParam('q', searchDraft.trim());
          }}
        >
          <TextInput
            id="waitlist-event"
            label="Mã sự kiện (event_id)"
            value={eventId}
            onChange={(e) => setParam('event_id', e.target.value.trim())}
            placeholder="UUID sự kiện"
          />
          <SelectField
            id="waitlist-source"
            label="Nguồn"
            value={sourceType}
            onChange={(e) => setParam('source_type', e.target.value)}
          >
            <option value="">Tất cả</option>
            <option value="direct">Đăng ký trực tiếp</option>
            <option value="speaker_fallback">Dự phòng từ đơn trình bày</option>
          </SelectField>
          <SelectField
            id="waitlist-applicant-status"
            label="Tài khoản"
            value={applicantStatus}
            onChange={(e) => setParam('applicant_status', e.target.value)}
          >
            <option value="">Tất cả</option>
            <option value="active">Đang hoạt động</option>
            <option value="suspended">Bị tạm khóa</option>
          </SelectField>
          <TextInput
            id="waitlist-q"
            label="Tìm theo tên, email hoặc sự kiện"
            value={searchDraft}
            maxLength={100}
            onChange={(e) => setSearchDraft(e.target.value)}
          />
          <SelectField
            id="waitlist-sort"
            label="Sắp xếp"
            value={sort}
            onChange={(e) => setParam('sort', e.target.value)}
          >
            <option value="waitlisted_at">Vào sớm nhất trước (FIFO)</option>
            <option value="-waitlisted_at">Vào gần nhất trước</option>
          </SelectField>
          <div className="flex items-end">
            <Button type="submit" variant="secondary">
              Lọc
            </Button>
          </div>
        </form>

        {eventId ? (
          <form className="flex items-end gap-2 mt-4 flex-wrap" onSubmit={promoteNext}>
            <TextInput
              id="waitlist-batch-count"
              label="Chuyển N người đầu danh sách sang chờ duyệt"
              type="number"
              min={1}
              max={50}
              value={batchCount}
              onChange={(e) => setBatchCount(e.target.value)}
            />
            <Button type="submit" loading={busyId === 'batch'} disabled={busyId !== null}>
              Chuyển theo FIFO
            </Button>
          </form>
        ) : (
          <p className="text-xs text-subtle mt-3" style={{ marginBottom: 0 }}>
            Chọn một sự kiện (event_id) để chuyển hàng loạt theo FIFO.
          </p>
        )}
      </Card>

      <div role="status" aria-live="polite">
        {success ? <Alert tone="success">{success}</Alert> : null}
      </div>
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {loadError ? (
        <Alert tone="destructive">
          {loadError}{' '}
          <Button variant="secondary" size="sm" onClick={() => void load()}>
            Thử lại
          </Button>
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách chờ..." />
      ) : result && result.data.length === 0 ? (
        <EmptyState title="Không có ai trong danh sách chờ" description="Thử thay đổi bộ lọc." />
      ) : result ? (
        <div className="flex flex-col gap-3" aria-busy={loading}>
          {result.data.map((item) => {
            const own = user?.id === item.user.id;
            return (
              <Card key={item.id} compact>
                <div className="flex items-start justify-between gap-4 flex-wrap">
                  <div style={{ flex: 1, minWidth: 240 }}>
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone={registrationStatusBadgeTone(item.effective_status)}>
                        {registrationStatusLabel(item.effective_status, item.status)}
                      </Badge>
                      {item.fifo_position ? (
                        <Badge tone="outline">Vị trí #{item.fifo_position}</Badge>
                      ) : null}
                      {item.source_type === 'speaker_fallback' ? (
                        <Badge tone="outline">Dự phòng từ đơn trình bày</Badge>
                      ) : null}
                      {item.user.status !== 'active' ? (
                        <Badge tone="destructive">Tài khoản bị khóa</Badge>
                      ) : null}
                    </div>
                    <div className="mt-2 font-semibold">
                      {item.user.name} · <span className="text-sm text-muted">{item.user.email}</span>
                    </div>
                    <div className="text-sm text-muted mt-1">
                      <Link to={`/admin/events/${item.event_id}`}>{item.event_title}</Link> ·{' '}
                      {formatEventDateTime(item.event_starts_at)} · còn {item.seats_remaining}/
                      {item.event_capacity} chỗ · {item.active_pending_count} đơn chờ duyệt
                    </div>
                    <div className="text-xs text-subtle mt-1 tabular-nums">
                      Vào danh sách chờ lúc {formatEventDateTime(item.waitlisted_at)}
                    </div>
                    <div className="mt-2 text-xs" style={{ whiteSpace: 'pre-line' }}>
                      <strong>Lý do tham gia:</strong> {item.reason}
                    </div>
                  </div>
                  <div className="flex items-center gap-2 flex-wrap">
                    {own ? (
                      <span className="text-xs text-subtle">
                        Bạn không thể tự xử lý mục của chính mình.
                      </span>
                    ) : null}
                    <Button
                      size="sm"
                      onClick={() => void promote(item)}
                      disabled={!item.can_promote_fifo || busyId !== null}
                      loading={busyId === item.id && !dialog}
                    >
                      Chuyển sang chờ duyệt
                    </Button>
                    {item.can_promote_with_override && !item.can_promote_fifo ? (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={busyId !== null}
                        onClick={() => openDialog({ kind: 'override', item })}
                      >
                        Ưu tiên ngoại lệ
                      </Button>
                    ) : null}
                    <Button
                      size="sm"
                      variant="destructive-outline"
                      disabled={own || item.event_status !== 'published' || busyId !== null}
                      onClick={() => openDialog({ kind: 'reject', item })}
                    >
                      Từ chối
                    </Button>
                  </div>
                </div>
              </Card>
            );
          })}
          <Pagination meta={result.meta} onPageChange={(p) => setParam('page', String(p))} />
        </div>
      ) : null}

      <Modal
        open={dialog !== null}
        title={dialog?.kind === 'override' ? 'Ưu tiên ngoại lệ (bỏ qua FIFO)' : 'Từ chối mục danh sách chờ'}
        onClose={() => busyId === null && setDialog(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDialog(null)} disabled={busyId !== null}>
              Hủy
            </Button>
            <Button
              type="submit"
              form="waitlist-dialog-form"
              variant={dialog?.kind === 'reject' ? 'destructive' : 'primary'}
              loading={busyId !== null}
            >
              {dialog?.kind === 'override' ? 'Xác nhận ưu tiên' : 'Xác nhận từ chối'}
            </Button>
          </>
        }
      >
        <form id="waitlist-dialog-form" className="form-stack" onSubmit={submitDialog} noValidate>
          {dialog?.kind === 'override' ? (
            <Alert tone="warning">
              Người này không đứng đầu danh sách chờ. Lý do sẽ được lưu vào nhật ký kiểm toán.{' '}
              {PROMOTION_NOTICE}
            </Alert>
          ) : null}
          <TextareaField
            id="waitlist-dialog-text"
            label={dialog?.kind === 'override' ? 'Lý do ưu tiên ngoại lệ' : 'Lý do từ chối'}
            required
            rows={3}
            value={dialogText}
            onChange={(e) => {
              setDialogText(e.target.value);
              if (dialogError) setDialogError(null);
            }}
            error={dialogError ?? undefined}
            hint={dialog?.kind === 'override' ? 'Từ 1 đến 500 ký tự.' : 'Từ 1 đến 1000 ký tự.'}
          />
        </form>
      </Modal>
    </div>
  );
}
