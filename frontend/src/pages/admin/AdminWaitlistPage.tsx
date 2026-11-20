import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { Pagination } from '../../components/ui/Pagination';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  computeEffectiveRegistrationStatus,
  EXTRA_SLOT_PENDING_NOTICE,
  formatEventDateTime,
  formatPendingAge,
  PROMOTION_NOTICE,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars } from '../../lib/validation';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminRegistrationView,
  GrantExtraSlotsResult,
  LifecycleFilter,
  ListResponse,
  PromoteNextResult,
  WaitlistItemView,
} from '../../types/api';

type Dialog =
  | { kind: 'override'; item: WaitlistItemView }
  | { kind: 'reject'; item: WaitlistItemView }
  | null;

interface OverCapacityPromptState {
  requestedCount: number;
  candidatePromoteCount: number;
  openGeneralReviewSlots: number;
  overCapacityCount: number;
  baseCapacity: number | null;
  generalRegisteredCount: number | null;
  eligibleGeneralPendingCount: number | null;
}

function normalizeLifecycle(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

/**
 * v1.7 / v1.10 Admin waiting list (API-66 list, API-67 promote, API-68 promote-next,
 * API-69 reject, API-86 single & multi-select targeted extra slots).
 * Promotion and targeted extra-slot allocation only move entries to "awaiting review";
 * attendance is NEVER confirmed until Admin approves via API-50.
 */
export function AdminWaitlistPage() {
  useDocumentTitle('Quản lý danh sách chờ');
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventId = searchParams.get('event_id') || '';
  const lifecycle = normalizeLifecycle(searchParams.get('lifecycle'));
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
  const [syncedQ, setSyncedQ] = useState(q);
  if (q !== syncedQ) {
    setSyncedQ(q);
    if (searchDraft.trim() !== q) {
      setSearchDraft(q);
    }
  }
  const [batchCount, setBatchCount] = useState('1');
  const [overCapacityPrompt, setOverCapacityPrompt] = useState<OverCapacityPromptState | null>(
    null,
  );

  // Targeted Extra Slots (API-86) selection & modal state
  const [selectedMap, setSelectedMap] = useState<Map<string, WaitlistItemView>>(() => new Map());
  const [grantTargets, setGrantTargets] = useState<WaitlistItemView[] | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantFifoReason, setGrantFifoReason] = useState('');
  const [forceFifoOverride, setForceFifoOverride] = useState(false);
  const [grantFieldErrors, setGrantFieldErrors] = useState<Record<string, string>>({});
  const [grantFormError, setGrantFormError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchDraft.trim();
      if (trimmed !== q) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.delete('page');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchDraft, q, searchParams, setSearchParams]);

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
          ...(lifecycle !== 'all' ? { lifecycle } : {}),
          ...(sourceType ? { source_type: sourceType } : {}),
          ...(applicantStatus ? { applicant_status: applicantStatus } : {}),
          ...(hasMinSearchTermLength(q) ? { q: q.trim() } : {}),
          sort,
          page,
          page_size: 20,
        },
      });
      if (reqId === reqIdRef.current) {
        setResult(res);
        setNowMs(Date.now());
        // Prune selected items that are no longer waitlisted or eligible
        setSelectedMap((prev) => {
          if (prev.size === 0) return prev;
          const byId = new Map(res.data.map((row) => [row.id, row]));
          const next = new Map<string, WaitlistItemView>();
          for (const [id, oldItem] of prev.entries()) {
            const refreshed = byId.get(id);
            if (refreshed) {
              if (refreshed.status === 'waitlisted' && refreshed.user.status === 'active') {
                next.set(id, refreshed);
              }
            } else if (!eventId || oldItem.event_id === eventId) {
              next.set(id, oldItem);
            }
          }
          return next;
        });
      }
    } catch (err) {
      if (reqId === reqIdRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, [eventId, lifecycle, sourceType, applicantStatus, q, sort, page]);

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
    if (key === 'event_id' || key === 'lifecycle') {
      setSelectedMap(new Map());
    }
    setSearchParams(next);
  };

  const isRowExpired = useCallback(
    (item: WaitlistItemView): boolean => {
      const effective = computeEffectiveRegistrationStatus(
        item.status,
        item.event_status,
        item.event_starts_at,
        item.effective_status,
        nowMs,
      );
      if (
        effective === 'waitlist_expired' ||
        effective === 'event_completed' ||
        effective === 'event_cancelled' ||
        item.event_status !== 'published'
      ) {
        return true;
      }
      const startsMs = new Date(item.event_starts_at).getTime();
      return Number.isFinite(startsMs) && startsMs <= nowMs;
    },
    [nowMs],
  );

  const isRowSelectableForExtraSlot = useCallback(
    (item: WaitlistItemView): boolean => {
      if (isRowExpired(item)) return false;
      if (user?.id === item.user.id) return false;
      if (item.user.status !== 'active') return false;
      return item.status === 'waitlisted';
    },
    [isRowExpired, user?.id],
  );

  const selectedItems = useMemo(() => Array.from(selectedMap.values()), [selectedMap]);
  const selectedEventId = selectedItems[0]?.event_id ?? null;

  const selectableCurrentPageRows = useMemo(() => {
    if (!result) return [];
    return result.data.filter(
      (item) =>
        isRowSelectableForExtraSlot(item) &&
        (!selectedEventId || item.event_id === selectedEventId),
    );
  }, [result, isRowSelectableForExtraSlot, selectedEventId]);

  const canSelectAllCurrentPage = useMemo(() => {
    if (selectableCurrentPageRows.length === 0) return false;
    const distinctEvents = new Set(selectableCurrentPageRows.map((r) => r.event_id));
    return distinctEvents.size === 1;
  }, [selectableCurrentPageRows]);

  const allSelectableChecked =
    canSelectAllCurrentPage &&
    selectableCurrentPageRows.every((row) => selectedMap.has(row.id));

  const toggleSelectRow = (item: WaitlistItemView) => {
    if (!isRowSelectableForExtraSlot(item)) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (next.has(item.id)) {
        next.delete(item.id);
      } else {
        const currentFirst = next.values().next().value as WaitlistItemView | undefined;
        if (currentFirst && currentFirst.event_id !== item.event_id) {
          return prev;
        }
        next.set(item.id, item);
      }
      return next;
    });
  };

  const toggleSelectAllOnPage = () => {
    if (!canSelectAllCurrentPage) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (allSelectableChecked) {
        for (const row of selectableCurrentPageRows) {
          next.delete(row.id);
        }
      } else {
        for (const row of selectableCurrentPageRows) {
          next.set(row.id, row);
        }
      }
      return next;
    });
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

  const executePromoteNext = async (count: number, confirmOverCapacity: boolean) => {
    if (!eventId) return;
    setBusyId('batch');
    setActionError(null);
    setSuccess(null);
    try {
      const res = await apiFetch<PromoteNextResult>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/waitlist/promote-next`,
        {
          method: 'POST',
          body: confirmOverCapacity
            ? { count, confirm_over_capacity: true }
            : { count },
        },
      );
      setOverCapacityPrompt(null);
      setSuccess(
        `Đã chuyển ${res.promoted_count} người sang chờ duyệt theo thứ tự FIFO; còn ${res.remaining_eligible_waitlist_count} người đủ điều kiện đang chờ. Suất tham dự chưa được xác nhận cho tới khi Admin phê duyệt.`,
      );
      await load();
    } catch (err) {
      if (
        err instanceof ApiError &&
        err.status === 409 &&
        err.code === 'over_capacity_confirmation_required' &&
        !confirmOverCapacity
      ) {
        const cand = readErrorNumber(err.errors, 'candidate_promote_count') ?? count;
        const openSlots = readErrorNumber(err.errors, 'open_general_review_slots') ?? 0;
        const over =
          readErrorNumber(err.errors, 'over_capacity_count') ?? Math.max(1, cand - openSlots);
        setOverCapacityPrompt({
          requestedCount: count,
          candidatePromoteCount: cand,
          openGeneralReviewSlots: openSlots,
          overCapacityCount: over,
          baseCapacity: readErrorNumber(err.errors, 'base_capacity'),
          generalRegisteredCount: readErrorNumber(err.errors, 'general_registered_count'),
          eligibleGeneralPendingCount: readErrorNumber(err.errors, 'eligible_general_pending_count'),
        });
        return;
      }
      // promote-next is not idempotent: never auto-retry, reload the queue instead.
      setOverCapacityPrompt(null);
      setActionError(getFriendlyErrorMessage(err));
      await load();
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
    await executePromoteNext(count, false);
  };

  const openGrantModal = (targets: WaitlistItemView[]) => {
    if (targets.length === 0) return;
    setGrantTargets(targets);
    setGrantReason('');
    setGrantFifoReason('');
    setForceFifoOverride(false);
    setGrantFieldErrors({});
    setGrantFormError(null);
  };

  const batchNeedsFifoOverride = useMemo(() => {
    if (!grantTargets || grantTargets.length === 0) return false;
    if (forceFifoOverride) return true;
    const positions = grantTargets
      .map((t) => t.fifo_position)
      .filter((p): p is number => typeof p === 'number' && p >= 1);
    if (positions.length !== grantTargets.length) {
      // Unknown FIFO position on a waitlisted row — require override if can_promote_fifo is false on single row
      return grantTargets.some((t) => !t.can_promote_fifo);
    }
    const maxPos = Math.max(...positions);
    return maxPos > positions.length;
  }, [grantTargets, forceFifoOverride]);

  const handleGrantSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!grantTargets || grantTargets.length === 0) return;
    setGrantFieldErrors({});
    setGrantFormError(null);

    const errs: Record<string, string> = {};
    const cleanGrantReason = grantReason.trim();
    const grantLen = countChars(cleanGrantReason);
    if (grantLen < 1 || grantLen > 500) {
      errs.grant_reason = 'Vui lòng nhập lý do cấp suất bổ sung (1 đến 500 ký tự).';
    }

    const cleanFifoReason = grantFifoReason.trim();
    if (batchNeedsFifoOverride) {
      const fifoLen = countChars(cleanFifoReason);
      if (fifoLen < 1 || fifoLen > 500) {
        errs.fifo_override_reason =
          'Vui lòng nhập lý do bỏ qua thứ tự FIFO danh sách chờ (1 đến 500 ký tự).';
      }
    }

    if (Object.keys(errs).length > 0) {
      setGrantFieldErrors(errs);
      return;
    }

    const targetEventId = grantTargets[0].event_id;
    const registrationIds = grantTargets.map((t) => t.id);

    setGrantSubmitting(true);
    try {
      const res = await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(targetEventId)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: registrationIds,
            grant_reason: cleanGrantReason,
            ...(batchNeedsFifoOverride
              ? {
                  override_fifo: true,
                  fifo_override_reason: cleanFifoReason,
                }
              : {}),
          },
        },
      );
      setGrantTargets(null);
      setSelectedMap((prev) => {
        const next = new Map(prev);
        for (const id of registrationIds) {
          next.delete(id);
        }
        return next;
      });
      setSuccess(
        `Đã cấp ${res.granted_count} suất bổ sung đích danh và chuyển sang chờ duyệt. Hãy phê duyệt cuối cùng tại Hàng chờ duyệt tham dự — suất tham dự chưa được xác nhận.`,
      );
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'waitlist_fifo_violation') {
        setForceFifoOverride(true);
        setGrantFormError(
          'Có ứng viên hợp lệ đứng trước trong danh sách chờ chưa được chọn trong lô này. Vui lòng nhập lý do bỏ qua thứ tự FIFO để xác nhận.',
        );
        return;
      }
      const fields = extractFieldErrors(err);
      setGrantFieldErrors(fields);
      setGrantFormError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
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

  const filteredEventSample = eventId
    ? result?.data.find((item) => item.event_id === eventId)
    : undefined;
  const filteredEventExpired = filteredEventSample ? isRowExpired(filteredEventSample) : false;
  const filteredEventLockedExplain = filteredEventSample
    ? filteredEventSample.event_status === 'completed'
      ? 'Sự kiện đã kết thúc — không thể chuyển thêm ứng viên từ danh sách chờ.'
      : filteredEventSample.event_status === 'cancelled'
        ? 'Sự kiện đã hủy — không thể chuyển ứng viên từ danh sách chờ.'
        : filteredEventExpired
          ? 'Sự kiện đã bắt đầu — danh sách chờ đã hết hạn chuyển duyệt.'
          : null
    : null;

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
            id="waitlist-lifecycle"
            label="Vòng đời sự kiện"
            value={lifecycle}
            onChange={(e) =>
              setParam('lifecycle', e.target.value === 'all' ? '' : e.target.value)
            }
          >
            <option value="all">Tất cả</option>
            <option value="active">Đang mở xử lý</option>
            <option value="expired">Đã qua giờ / Đã đóng</option>
          </SelectField>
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
            <option value="deactivated">Đã đóng</option>
          </SelectField>
          <TextInput
            id="waitlist-q"
            label="Tìm theo tên, email hoặc sự kiện"
            type="search"
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="Tìm theo tên, email hoặc sự kiện..."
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
          <div className="mt-4 flex flex-col gap-2">
            {filteredEventSample ? (
              <div className="text-xs text-muted pill-balance-row tabular-nums">
                <span>
                  Sự kiện: <strong>{filteredEventSample.event_title}</strong>
                </span>
                <span>
                  · Ghế thường: {filteredEventSample.event_registered_count}/
                  {filteredEventSample.event_capacity} (còn {filteredEventSample.seats_remaining}{' '}
                  chỗ)
                </span>
                {filteredEventSample.open_general_review_slots !== undefined ? (
                  <span>
                    · Slot xem xét chung trống:{' '}
                    <strong>{filteredEventSample.open_general_review_slots}</strong>
                  </span>
                ) : null}
                {(filteredEventSample.allocated_extra_count ?? 0) > 0 ? (
                  <Badge tone="outline">
                    {filteredEventSample.allocated_extra_count} suất bổ sung đang mở
                  </Badge>
                ) : null}
                {!filteredEventExpired && (filteredEventSample.stalled_pending_count ?? 0) > 0 ? (
                  <Badge tone="destructive">
                    {filteredEventSample.stalled_pending_count} đơn chờ duyệt quá hạn
                  </Badge>
                ) : null}
              </div>
            ) : null}
            <form className="flex items-end gap-2 flex-wrap" onSubmit={promoteNext}>
              <TextInput
                id="waitlist-batch-count"
                label="Chuyển N người đầu danh sách sang chờ duyệt"
                type="number"
                min={1}
                max={50}
                disabled={filteredEventExpired}
                value={batchCount}
                onChange={(e) => setBatchCount(e.target.value)}
              />
              <Button
                type="submit"
                loading={busyId === 'batch'}
                disabled={busyId !== null || filteredEventExpired}
              >
                Chuyển theo FIFO
              </Button>
            </form>
            {filteredEventLockedExplain ? (
              <p className="text-xs text-subtle m-0">{filteredEventLockedExplain}</p>
            ) : null}
          </div>
        ) : (
          <p className="text-xs text-subtle mt-3 mb-0">
            Chọn một sự kiện (event_id) để chuyển hàng loạt theo FIFO. Bạn cũng có thể tích chọn các
            ứng viên cùng sự kiện bên dưới để cấp suất bổ sung đích danh.
          </p>
        )}
      </Card>

      {selectedItems.length > 0 ? (
        <div className="batch-selection-bar" role="region" aria-label="Thao tác cấp suất bổ sung hàng loạt">
          <div className="text-sm">
            Đã chọn <strong>{selectedItems.length}</strong> ứng viên thuộc sự kiện{' '}
            <strong>{selectedItems[0].event_title}</strong>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setSelectedMap(new Map())}
              disabled={grantSubmitting}
            >
              Bỏ chọn
            </Button>
            <Button
              size="sm"
              onClick={() => openGrantModal(selectedItems)}
              disabled={busyId !== null || grantSubmitting}
            >
              Cấp suất bổ sung ({selectedItems.length})
            </Button>
          </div>
        </div>
      ) : null}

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
          {canSelectAllCurrentPage ? (
            <div className="flex items-center gap-2 text-xs text-muted">
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={allSelectableChecked}
                  onChange={toggleSelectAllOnPage}
                />
                <span>
                  Chọn tất cả ứng viên hợp lệ trên trang ({selectableCurrentPageRows.length})
                </span>
              </label>
            </div>
          ) : null}

          {result.data.map((item) => {
            const own = user?.id === item.user.id;
            const effectiveStatus = computeEffectiveRegistrationStatus(
              item.status,
              item.event_status,
              item.event_starts_at,
              item.effective_status,
              nowMs,
            );
            const expired = isRowExpired(item);
            const checked = selectedMap.has(item.id);
            const differentSelectedEvent =
              Boolean(selectedEventId) && selectedEventId !== item.event_id;
            const canSelectRow =
              isRowSelectableForExtraSlot(item) && (!differentSelectedEvent || checked);
            const canGrantSingle = isRowSelectableForExtraSlot(item) && busyId === null;
            const waitAgeSeconds = !expired
              ? Math.max(0, Math.floor((nowMs - new Date(item.waitlisted_at).getTime()) / 1000))
              : null;
            const waitAgeLabel = formatPendingAge(waitAgeSeconds);
            const stalledCount = expired ? 0 : (item.stalled_pending_count ?? 0);

            const expiredRowExplanation =
              effectiveStatus === 'event_completed'
                ? 'Sự kiện đã kết thúc — không thể chuyển duyệt hoặc cấp suất bổ sung.'
                : effectiveStatus === 'event_cancelled'
                  ? 'Sự kiện đã hủy — danh sách chờ không còn hiệu lực.'
                  : expired
                    ? 'Sự kiện đã bắt đầu — danh sách chờ đã hết hạn (vẫn có thể Từ chối để đóng hồ sơ).'
                    : null;

            return (
              <Card key={item.id} compact>
                <div className="flex items-start justify-between gap-4 flex-wrap">
                  <div className="flex items-start gap-3 participation-item-main">
                    <input
                      type="checkbox"
                      className="row-checkbox mt-1"
                      aria-label={`Chọn cấp suất bổ sung cho ${item.user.name}`}
                      checked={checked}
                      disabled={!canSelectRow}
                      title={
                        differentSelectedEvent
                          ? 'Chỉ có thể chọn nhiều ứng viên thuộc cùng một sự kiện'
                          : expiredRowExplanation ?? undefined
                      }
                      onChange={() => toggleSelectRow(item)}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="pill-balance-row">
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status)}
                        </Badge>
                        {item.fifo_position && !expired ? (
                          <Badge tone="outline">Vị trí #{item.fifo_position}</Badge>
                        ) : null}
                        <Badge tone="outline">
                          {item.source_type === 'speaker_fallback'
                            ? 'Dự phòng từ đơn trình bày'
                            : 'Đăng ký trực tiếp'}
                        </Badge>
                        {!expired && item.is_eligible_for_auto_promote ? (
                          <Badge tone="neutral">Đủ điều kiện tự động chuyển</Badge>
                        ) : null}
                        {item.user.status !== 'active' ? (
                          <Badge tone="destructive">
                            {item.user.status === 'deactivated'
                              ? 'Tài khoản đã đóng'
                              : 'Tài khoản bị khóa'}
                          </Badge>
                        ) : null}
                        {stalledCount > 0 ? (
                          <Badge tone="destructive">{stalledCount} đơn quá hạn</Badge>
                        ) : null}
                      </div>
                      <div className="mt-2 font-semibold">
                        {item.user.name} ·{' '}
                        <span className="text-sm text-muted">{item.user.email}</span>
                      </div>
                      <div className="mt-1">
                        <ApplicantAttendanceBadge
                          applicantId={item.user.id}
                          attendance={item.applicant_attendance}
                        />
                      </div>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        <Link to={`/admin/events/${item.event_id}`} className="link-underline">
                          {item.event_title}
                        </Link>{' '}
                        · {formatEventDateTime(item.event_starts_at)} · còn {item.seats_remaining}/
                        {item.event_capacity} chỗ · {item.active_pending_count} đơn chờ duyệt
                        {item.open_general_review_slots !== undefined
                          ? ` · ${item.open_general_review_slots} slot xem xét trống`
                          : ''}
                        {(item.allocated_extra_count ?? 0) > 0
                          ? ` · ${item.allocated_extra_count} suất bổ sung đang mở`
                          : ''}
                      </div>
                      <div className="text-xs text-subtle mt-1 tabular-nums">
                        Vào danh sách chờ lúc {formatEventDateTime(item.waitlisted_at)}
                        {waitAgeLabel ? ` · Đã chờ ${waitAgeLabel}` : ''}
                      </div>
                      <div className="mt-2 text-xs pre-line">
                        <strong>Lý do tham gia:</strong> {item.reason}
                      </div>
                      {expiredRowExplanation ? (
                        <div className="mt-2 text-xs text-subtle">{expiredRowExplanation}</div>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex flex-col items-end gap-2">
                    {own ? (
                      <span className="text-xs text-subtle">
                        Bạn không thể tự xử lý mục của chính mình.
                      </span>
                    ) : null}
                    <div className="flex items-center gap-2 flex-wrap">
                      <Button
                        size="sm"
                        onClick={() => void promote(item)}
                        disabled={!item.can_promote_fifo || expired || own || busyId !== null}
                        loading={busyId === item.id && !dialog}
                      >
                        Chuyển sang chờ duyệt
                      </Button>
                      {item.can_promote_with_override &&
                      !item.can_promote_fifo &&
                      !expired &&
                      !own ? (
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
                        variant="secondary"
                        disabled={!canGrantSingle}
                        onClick={() => openGrantModal([item])}
                      >
                        Cấp suất bổ sung
                      </Button>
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
                </div>
              </Card>
            );
          })}
          <Pagination meta={result.meta} onPageChange={(p) => setParam('page', String(p))} />
        </div>
      ) : null}

      <Modal
        open={dialog !== null}
        title={
          dialog?.kind === 'override'
            ? 'Ưu tiên ngoại lệ (bỏ qua FIFO)'
            : 'Từ chối mục danh sách chờ'
        }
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

      <Modal
        open={overCapacityPrompt !== null}
        title="Xác nhận chuyển vượt chỗ xem xét trống"
        onClose={() => busyId === null && setOverCapacityPrompt(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setOverCapacityPrompt(null)}
              disabled={busyId !== null}
            >
              Hủy
            </Button>
            <Button
              loading={busyId === 'batch'}
              onClick={() =>
                overCapacityPrompt &&
                void executePromoteNext(overCapacityPrompt.requestedCount, true)
              }
            >
              Xác nhận chuyển vượt chỗ trống
            </Button>
          </>
        }
      >
        {overCapacityPrompt ? (
          <div className="form-stack">
            <Alert tone="warning">
              Bạn đang yêu cầu chuyển <strong>{overCapacityPrompt.candidatePromoteCount}</strong>{' '}
              ứng viên lên chờ duyệt, nhưng sự kiện hiện chỉ còn{' '}
              <strong>{overCapacityPrompt.openGeneralReviewSlots}</strong> chỗ xem xét thường trống
              (vượt <strong>{overCapacityPrompt.overCapacityCount}</strong> đơn so với số chỗ trống
              hiện tại).
            </Alert>
            <p className="text-sm text-muted m-0">
              {overCapacityPrompt.baseCapacity !== null &&
              overCapacityPrompt.generalRegisteredCount !== null ? (
                <>
                  Sức chứa thường hiện tại: {overCapacityPrompt.generalRegisteredCount}/
                  {overCapacityPrompt.baseCapacity} đã xác nhận
                  {overCapacityPrompt.eligibleGeneralPendingCount !== null
                    ? ` · ${overCapacityPrompt.eligibleGeneralPendingCount} đơn đang chờ duyệt`
                    : ''}
                  .{' '}
                </>
              ) : null}
              {PROMOTION_NOTICE}
            </p>
          </div>
        ) : null}
      </Modal>

      <Modal
        open={grantTargets !== null}
        title={
          grantTargets && grantTargets.length > 1
            ? `Cấp suất bổ sung đích danh (${grantTargets.length} ứng viên)`
            : 'Cấp suất bổ sung đích danh'
        }
        onClose={() => !grantSubmitting && setGrantTargets(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantTargets(null)}
              disabled={grantSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="grant-extra-slots-form"
              loading={grantSubmitting}
            >
              Xác nhận cấp suất bổ sung
            </Button>
          </>
        }
      >
        <form
          id="grant-extra-slots-form"
          className="form-stack"
          onSubmit={handleGrantSubmit}
          noValidate
        >
          {grantFormError ? <Alert tone="destructive">{grantFormError}</Alert> : null}
          <Alert tone="info">{EXTRA_SLOT_PENDING_NOTICE}</Alert>

          {grantTargets ? (
            <div className="text-xs text-muted">
              <strong>Ứng viên được chọn ({grantTargets.length}):</strong>{' '}
              {grantTargets
                .map((t) =>
                  t.fifo_position ? `${t.user.name} (#${t.fifo_position})` : t.user.name,
                )
                .join(', ')}
            </div>
          ) : null}

          <TextareaField
            id="grant-extra-reason"
            label="Lý do cấp suất bổ sung"
            required
            rows={3}
            placeholder="VD: Bổ sung suất đại diện ban chủ nhiệm CLB đối tác..."
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantFieldErrors.grant_reason) {
                setGrantFieldErrors((prev) => ({ ...prev, grant_reason: '' }));
              }
            }}
            error={grantFieldErrors.grant_reason || undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự (chỉ lưu nội bộ cho Admin kiểm toán, không gửi cho ứng viên)."
          />

          {batchNeedsFifoOverride ? (
            <>
              <Alert tone="warning">
                Lựa chọn hiện tại bỏ qua ít nhất một ứng viên hợp lệ đứng trước trong danh sách chờ.
                Vui lòng nêu rõ lý do bỏ qua thứ tự FIFO để ghi vào nhật ký kiểm toán.
              </Alert>
              <TextareaField
                id="grant-fifo-override-reason"
                label="Lý do bỏ qua thứ tự FIFO"
                required
                rows={3}
                placeholder="VD: Ưu tiên đại diện đối tác đồng tổ chức theo biên bản hợp tác..."
                value={grantFifoReason}
                onChange={(e) => {
                  setGrantFifoReason(e.target.value);
                  if (grantFieldErrors.fifo_override_reason) {
                    setGrantFieldErrors((prev) => ({ ...prev, fifo_override_reason: '' }));
                  }
                }}
                error={grantFieldErrors.fifo_override_reason || undefined}
                hint="Bắt buộc từ 1 đến 500 ký tự khi không chọn liền mạch từ đầu danh sách chờ."
              />
            </>
          ) : null}
        </form>
      </Modal>
    </div>
  );
}
