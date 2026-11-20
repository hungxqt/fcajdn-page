import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { AlertTriangle, Check, Clock, PlusCircle, Search, X } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { BatchReviewModal } from '../../components/admin/BatchReviewModal';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { Pagination } from '../../components/ui/Pagination';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  computeEffectiveRegistrationStatus,
  EXTRA_SLOT_PENDING_NOTICE,
  formatEventDateTime,
  formatPendingAge,
  promotionModeLabel,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars, REVIEW_NOTE_MAX, validateReviewNote } from '../../lib/validation';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminRegistrationListResponse,
  AdminRegistrationSort,
  AdminRegistrationView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  GrantExtraSlotsResult,
  LifecycleFilter,
  QueueCategoryFilter,
  RegistrationStatus,
} from '../../types/api';

const MAX_BATCH_REVIEW = 50;

const VALID_STATUSES: RegistrationStatus[] = [
  'waitlisted',
  'pending',
  'registered',
  'rejected',
  'cancelled',
];

const VALID_SORTS: AdminRegistrationSort[] = [
  'priority',
  'applied_at',
  '-applied_at',
  'pending_since',
  '-pending_since',
];

function normalizeStatusParam(raw: string | null): RegistrationStatus {
  if (raw && VALID_STATUSES.includes(raw as RegistrationStatus)) {
    return raw as RegistrationStatus;
  }
  return 'pending';
}

function normalizeLifecycleParam(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

function normalizeQueueCategoryParam(raw: string | null): QueueCategoryFilter {
  if (raw === 'direct_pending' || raw === 'promoted_waitlist' || raw === 'targeted_extra') {
    return raw;
  }
  return 'all';
}

function normalizeSortParam(
  raw: string | null,
  status: RegistrationStatus,
): AdminRegistrationSort {
  if (raw && VALID_SORTS.includes(raw as AdminRegistrationSort)) {
    return raw as AdminRegistrationSort;
  }
  return status === 'pending' ? 'priority' : 'applied_at';
}

interface PriorityOverrideModalState {
  item: AdminRegistrationView;
  priorityRank: number | null;
  aheadCount: number | null;
}

export function AdminRegistrationsQueuePage() {
  useDocumentTitle('Duyệt đăng ký tham dự');
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventIdParam = searchParams.get('event_id') || '';
  const status = normalizeStatusParam(searchParams.get('status'));
  const lifecycle = normalizeLifecycleParam(searchParams.get('lifecycle'));
  const queueCategory = normalizeQueueCategoryParam(searchParams.get('queue_category'));
  const stalledOnly = searchParams.get('stalled') === 'true';
  const rawStaleHours = searchParams.get('stale_hours');
  const parsedStaleHours = rawStaleHours ? Number(rawStaleHours) : null;
  const staleHoursValid =
    parsedStaleHours !== null &&
    Number.isInteger(parsedStaleHours) &&
    parsedStaleHours >= 1 &&
    parsedStaleHours <= 720
      ? parsedStaleHours
      : null;
  const staleFilterActive = status === 'pending' && staleHoursValid !== null;
  const qParam = searchParams.get('q') || '';
  const sort = normalizeSortParam(searchParams.get('sort'), status);
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) {
      setSearchInput(qParam);
    }
  }
  const [result, setResult] = useState<AdminRegistrationListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approvingId, setApprovingId] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDecision, setBatchDecision] = useState<BatchReviewDecision | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);

  // Priority Override modal (API-50)
  const [priorityModal, setPriorityModal] = useState<PriorityOverrideModalState | null>(null);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReviewNote, setOverrideReviewNote] = useState('');
  const [overrideFieldErrors, setOverrideFieldErrors] = useState<Record<string, string>>({});
  const [overrideFormError, setOverrideFormError] = useState<string | null>(null);
  const [overrideSubmitting, setOverrideSubmitting] = useState(false);

  // Grant Targeted Extra Slot modal (API-86 for pending row)
  const [grantTarget, setGrantTarget] = useState<AdminRegistrationView | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.set('page', '1');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, qParam, searchParams, setSearchParams]);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<AdminRegistrationListResponse>(
        '/api/v1/admin/registrations',
        {
          query: {
            ...(eventIdParam ? { event_id: eventIdParam } : {}),
            status,
            ...(lifecycle !== 'all' ? { lifecycle } : {}),
            ...(queueCategory !== 'all' ? { queue_category: queueCategory } : {}),
            ...(stalledOnly ? { stalled: true } : {}),
            ...(staleFilterActive && staleHoursValid !== null
              ? { stale_hours: staleHoursValid }
              : {}),
            ...(hasMinSearchTermLength(qParam) ? { q: qParam.trim() } : {}),
            sort,
            page,
            page_size: 20,
          },
        },
      );
      if (reqId !== reqIdRef.current) return;
      setResult(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [
    eventIdParam,
    status,
    lifecycle,
    queueCategory,
    stalledOnly,
    staleFilterActive,
    staleHoursValid,
    qParam,
    sort,
    page,
  ]);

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
    setSelectedIds([]);
    setSelectionNotice(null);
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

  const openPriorityOverrideModal = (
    item: AdminRegistrationView,
    rankOverride?: number | null,
    aheadOverride?: number | null,
  ) => {
    setPriorityModal({
      item,
      priorityRank: rankOverride ?? item.priority_rank ?? null,
      aheadCount: aheadOverride ?? item.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReviewNote('');
    setOverrideFieldErrors({});
    setOverrideFormError(null);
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
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? item.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? item.ahead_count ?? null;
        openPriorityOverrideModal(item, rank, ahead);
        void load();
        return;
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && (err.status === 409 || err.status === 404)) {
        await load();
      }
    } finally {
      setApprovingId(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!priorityModal) return;
    setOverrideFieldErrors({});
    setOverrideFormError(null);

    const errs: Record<string, string> = {};
    const cleanReason = overrideReason.trim();
    const reasonLen = countChars(cleanReason);
    if (reasonLen < 1 || reasonLen > 500) {
      errs.override_reason = 'Vui lòng nhập lý do duyệt vượt thứ tự ưu tiên (1 đến 500 ký tự).';
    }
    const noteErr = validateReviewNote(overrideReviewNote, false);
    if (noteErr) {
      errs.review_note = noteErr;
    }

    if (Object.keys(errs).length > 0) {
      setOverrideFieldErrors(errs);
      return;
    }

    const cleanNote = overrideReviewNote.trim();
    setOverrideSubmitting(true);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(priorityModal.item.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanReason,
            ...(cleanNote ? { review_note: cleanNote } : {}),
          },
        },
      );
      const targetName = priorityModal.item.applicant.name;
      const targetTitle = priorityModal.item.event.title;
      setPriorityModal(null);
      setActionSuccess(
        `Đã phê duyệt vượt thứ tự ưu tiên cho ${targetName} tại sự kiện "${targetTitle}" (đã ghi nhật ký kiểm toán).`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setOverrideFieldErrors(fields);
      setOverrideFormError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setOverrideSubmitting(false);
    }
  };

  const openGrantExtraModal = (item: AdminRegistrationView) => {
    setGrantTarget(item);
    setGrantReason('');
    setGrantError(null);
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!grantTarget) return;
    const cleanReason = grantReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setGrantError('Vui lòng nhập lý do cấp suất bổ sung (1 đến 500 ký tự).');
      return;
    }

    setGrantSubmitting(true);
    setGrantError(null);
    try {
      await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(grantTarget.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [grantTarget.id],
            grant_reason: cleanReason,
          },
        },
      );
      const applicantName = grantTarget.applicant.name;
      setGrantTarget(null);
      setActionSuccess(
        `Đã cấp suất bổ sung riêng cho ${applicantName}. Đơn vẫn ở trạng thái chờ duyệt — hãy nhấn Phê duyệt để xác nhận chỗ và cấp vé.`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const filteredEventTitle = eventIdParam
    ? result?.data.find((item) => item.event.id === eventIdParam)?.event.title
    : undefined;

  const stalePendingCount = result?.stale_pending_count ?? 0;
  const showSelection = status === 'pending';

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (result?.data ?? []).filter(
            (item) =>
              item.status === 'pending' &&
              item.review?.approve_blocked_reason !== 'own_application',
          )
        : [],
    [result?.data, showSelection],
  );

  const selectableById = useMemo(
    () => new Map(selectableRows.map((item) => [item.id, item])),
    [selectableRows],
  );

  const effectiveSelectedIds = useMemo(
    () => (showSelection ? selectedIds.filter((id) => selectableById.has(id)) : []),
    [selectedIds, selectableById, showSelection],
  );

  const selectedRows = useMemo(
    () =>
      effectiveSelectedIds
        .map((id) => selectableById.get(id))
        .filter((item): item is AdminRegistrationView => Boolean(item)),
    [effectiveSelectedIds, selectableById],
  );

  const selectedEventIds = useMemo(
    () => Array.from(new Set(selectedRows.map((item) => item.event.id))),
    [selectedRows],
  );

  const mixedEvents = selectedEventIds.length > 1;
  const singleEventSummary =
    selectedEventIds.length === 1 ? selectedRows[0]?.event ?? null : null;

  const extraSlotSelectedCount = selectedRows.filter(
    (item) =>
      item.capacity_source === 'targeted_extra' ||
      item.queue_category === 'targeted_extra' ||
      item.extra_slot?.effective_status === 'allocated' ||
      item.extra_slot?.status === 'allocated',
  ).length;
  const generalSelectedCount = selectedRows.length - extraSlotSelectedCount;

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((item) => effectiveSelectedIds.includes(item.id));

  const clearSelection = () => {
    setSelectedIds([]);
    setSelectionNotice(null);
  };

  const toggleRow = (id: string) => {
    if (effectiveSelectedIds.includes(id)) {
      setSelectedIds(effectiveSelectedIds.filter((item) => item !== id));
      setSelectionNotice(null);
      return;
    }
    if (effectiveSelectedIds.length >= MAX_BATCH_REVIEW) {
      setSelectionNotice(`Mỗi lượt xử lý hàng loạt hỗ trợ tối đa ${MAX_BATCH_REVIEW} đơn.`);
      return;
    }
    setSelectedIds([...effectiveSelectedIds, id]);
    setSelectionNotice(null);
  };

  const toggleSelectAllVisible = () => {
    if (allVisibleSelected) {
      setSelectedIds([]);
      setSelectionNotice(null);
      return;
    }
    const nextIds = selectableRows.slice(0, MAX_BATCH_REVIEW).map((item) => item.id);
    setSelectedIds(nextIds);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(`Đã chọn tối đa ${MAX_BATCH_REVIEW} đơn trong một lượt xử lý.`);
    } else {
      setSelectionNotice(null);
    }
  };

  const handleBatchSuccess = async (res: BatchReviewRegistrationsView) => {
    setBatchDecision(null);
    clearSelection();
    if (res.decision === 'approve') {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} đơn đã ở trạng thái đã duyệt)`
          : '';
      setActionSuccess(
        `Đã duyệt hàng loạt ${res.approved_count}/${res.processed_count} đơn${alreadyNote}.`,
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} đơn đã ở trạng thái từ chối)`
          : '';
      const promotedNote =
        res.waitlist_promoted_count > 0
          ? `; đã tự động đôn ${res.waitlist_promoted_count} người từ danh sách chờ`
          : '';
      setActionSuccess(
        `Đã từ chối hàng loạt ${res.rejected_count}/${res.processed_count} đơn${alreadyNote}${promotedNote}.`,
      );
    }
    await load();
  };

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header">
        <div>
          <h1 className="page-title">Hàng chờ duyệt tham dự</h1>
          <p className="page-subtitle">
            Xem xét thứ tự ưu tiên FIFO, nguồn gốc hồ sơ và phê duyệt hoặc từ chối đơn đăng ký tham
            dự sự kiện. Đơn chờ duyệt chưa giữ chỗ cho tới khi được phê duyệt.
          </p>
        </div>
      </div>

      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title="Cảnh báo tồn đọng phê duyệt"
          action={
            !staleFilterActive ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => updateParam({ status: 'pending', stale_hours: '48' })}
              >
                Lọc đơn &gt; 48h
              </Button>
            ) : undefined
          }
        >
          Có <strong className="tabular-nums">{stalePendingCount}</strong> đơn chờ duyệt quá 48 giờ
          — nên ưu tiên rà soát hoặc xử lý hàng loạt để tránh nghẽn danh sách chờ.
        </Alert>
      ) : null}

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-3 flex-1">
            <div className="search-field-wrap">
              <Search size={15} className="search-field-icon" aria-hidden="true" />
              <input
                type="search"
                aria-label="Tìm theo tên, email ứng viên hoặc sự kiện"
                className="input input-with-search-icon"
                maxLength={100}
                autoCorrect="off"
                autoCapitalize="none"
                spellCheck={false}
                placeholder="Tìm theo tên, email ứng viên hoặc sự kiện..."
                value={searchInput}
                onChange={(e) => {
                  clearSelection();
                  setSearchInput(e.target.value);
                }}
              />
            </div>

            <select
              aria-label="Lọc trạng thái đơn đăng ký"
              className="select select-min-170"
              value={status}
              onChange={(e) => {
                const nextStatus = e.target.value as RegistrationStatus;
                updateParam({
                  status: nextStatus,
                  sort: nextStatus === 'pending' ? 'priority' : 'applied_at',
                  ...(nextStatus !== 'pending' ? { stale_hours: null } : {}),
                });
              }}
            >
              <option value="waitlisted">Danh sách chờ</option>
              <option value="pending">Chờ duyệt</option>
              <option value="registered">Đã được duyệt</option>
              <option value="rejected">Bị từ chối</option>
              <option value="cancelled">Đã hủy</option>
            </select>

            <select
              aria-label="Lọc vòng đời sự kiện"
              className="select select-min-170"
              value={lifecycle}
              onChange={(e) =>
                updateParam({ lifecycle: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">Tất cả thời điểm</option>
              <option value="active">Đang mở xử lý</option>
              <option value="expired">Đã qua giờ / Đã đóng</option>
            </select>

            <select
              aria-label="Lọc nguồn hàng đợi"
              className="select select-min-190"
              value={queueCategory}
              onChange={(e) =>
                updateParam({ queue_category: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">Tất cả nguồn đơn</option>
              <option value="direct_pending">Đăng ký trực tiếp</option>
              <option value="promoted_waitlist">Chuyển từ danh sách chờ</option>
              <option value="targeted_extra">Suất bổ sung riêng</option>
            </select>

            <select
              aria-label="Sắp xếp đơn đăng ký"
              className="select select-min-200"
              value={sort}
              onChange={(e) => updateParam({ sort: e.target.value })}
            >
              <option value="priority">Thứ tự ưu tiên FIFO</option>
              <option value="applied_at">Nộp sớm nhất trước</option>
              <option value="-applied_at">Nộp gần nhất trước</option>
              <option value="pending_since">Chờ duyệt lâu nhất trước</option>
              <option value="-pending_since">Chờ duyệt mới nhất trước</option>
            </select>

            <button
              type="button"
              className="btn btn-outline btn-sm filter-toggle-btn"
              aria-pressed={stalledOnly}
              onClick={() => updateParam({ stalled: stalledOnly ? null : 'true' })}
            >
              <AlertTriangle size={14} aria-hidden="true" />
              <span>Chỉ đơn quá hạn</span>
            </button>

            <button
              type="button"
              className="filter-chip"
              aria-pressed={staleFilterActive && staleHoursValid === 48}
              onClick={() => {
                if (staleFilterActive && staleHoursValid === 48) {
                  updateParam({ stale_hours: null });
                } else {
                  updateParam({ status: 'pending', stale_hours: '48' });
                }
              }}
            >
              <Clock size={14} aria-hidden="true" />
              <span>
                Chờ duyệt &gt; 48h{stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
              </span>
            </button>

            {eventIdParam ? (
              <div className="flex items-center gap-2">
                <Badge tone="neutral">Sự kiện: {filteredEventTitle || eventIdParam}</Badge>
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
                  {showSelection ? (
                    <th scope="col" className="table-checkbox-col">
                      <input
                        type="checkbox"
                        className="table-checkbox"
                        aria-label="Chọn tất cả đơn đang hiển thị"
                        checked={allVisibleSelected}
                        disabled={selectableRows.length === 0}
                        onChange={toggleSelectAllVisible}
                      />
                    </th>
                  ) : null}
                  <th scope="col">Người nộp &amp; Ưu tiên</th>
                  <th scope="col">Sự kiện &amp; Sức chứa</th>
                  <th scope="col">Lý do tham gia</th>
                  <th scope="col">Thời gian &amp; Tuổi đơn</th>
                  <th scope="col">Trạng thái</th>
                  <th scope="col">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((item) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    item.status,
                    item.event.status,
                    item.event.starts_at,
                    item.effective_status,
                    nowMs,
                  );
                  const eventStartsMs = new Date(item.event.starts_at).getTime();
                  const isPastOrInactiveEvent =
                    effectiveStatus === 'application_expired' ||
                    effectiveStatus === 'waitlist_expired' ||
                    effectiveStatus === 'event_completed' ||
                    effectiveStatus === 'event_cancelled' ||
                    item.event.status !== 'published' ||
                    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

                  // Past/started/completed/cancelled events NEVER show stalled warnings
                  const isStalledLive = Boolean(
                    item.is_stalled && item.status === 'pending' && !isPastOrInactiveEvent,
                  );
                  const livePendingAge =
                    !isPastOrInactiveEvent && item.status === 'pending'
                      ? formatPendingAge(item.pending_age_seconds)
                      : null;

                  const resolvedCategory =
                    item.queue_category ??
                    (item.extra_slot || item.capacity_source === 'targeted_extra'
                      ? 'targeted_extra'
                      : item.application?.waitlisted_at
                        ? 'promoted_waitlist'
                        : 'direct_pending');
                  const promoModeText = promotionModeLabel(item.application?.promotion_mode);

                  const blockedMsg = approveBlockedReasonLabel(item.review.approve_blocked_reason);
                  const rawReason = item.application?.reason?.trim();
                  const reasonChars = rawReason ? Array.from(rawReason) : [];
                  const reasonPreview =
                    reasonChars.length > 100
                      ? `${reasonChars.slice(0, 100).join('')}…`
                      : rawReason;

                  const isPendingRow = item.status === 'pending';
                  const canApproveWithOverride = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      !item.review.can_approve &&
                      item.review.can_approve_with_priority_override,
                  );
                  const hasActiveExtraAllocation =
                    item.extra_slot?.effective_status === 'allocated' ||
                    item.extra_slot?.status === 'allocated' ||
                    resolvedCategory === 'targeted_extra';
                  const canGrantExtraRow = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      item.applicant.status === 'active' &&
                      user?.id !== item.applicant.id &&
                      !hasActiveExtraAllocation,
                  );

                  const pastRowExplanation = isPendingRow
                    ? effectiveStatus === 'application_expired'
                      ? 'Sự kiện đã bắt đầu — không thể duyệt hoặc cấp suất bổ sung (có thể Từ chối ở trang chi tiết).'
                      : effectiveStatus === 'event_completed'
                        ? 'Sự kiện đã kết thúc — không thể duyệt hoặc từ chối.'
                        : effectiveStatus === 'event_cancelled'
                          ? 'Sự kiện đã hủy — đơn không còn hiệu lực xử lý.'
                          : null
                    : null;

                  const isOwnApplication =
                    item.review?.approve_blocked_reason === 'own_application';
                  const isSelected = effectiveSelectedIds.includes(item.id);

                  return (
                    <tr key={item.id}>
                      {showSelection ? (
                        <td className="table-checkbox-col">
                          <input
                            type="checkbox"
                            className="table-checkbox"
                            aria-label={`Chọn đơn của ${item.applicant.name}`}
                            checked={isSelected}
                            disabled={!isPendingRow || isOwnApplication}
                            title={
                              isOwnApplication
                                ? 'Không thể tự duyệt hoặc tự từ chối đơn của chính mình'
                                : undefined
                            }
                            onChange={() => toggleRow(item.id)}
                          />
                        </td>
                      ) : null}
                      <td>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-muted">{item.applicant.email}</div>
                        <div className="mt-1 pill-balance-row">
                          {!isPastOrInactiveEvent &&
                          isPendingRow &&
                          typeof item.priority_rank === 'number' ? (
                            <Badge tone="ink" className="tabular-nums">
                              Hạng #{item.priority_rank}
                            </Badge>
                          ) : null}
                          <Badge
                            tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'outline'}
                          >
                            {queueCategoryLabel(resolvedCategory)}
                            {resolvedCategory === 'promoted_waitlist' &&
                            item.application?.original_waitlist_position
                              ? ` (#${item.application.original_waitlist_position})`
                              : ''}
                          </Badge>
                          {resolvedCategory === 'promoted_waitlist' && promoModeText ? (
                            <Badge tone="neutral">{promoModeText}</Badge>
                          ) : null}
                          {item.application?.source_type === 'speaker_fallback' ? (
                            <Badge tone="outline">Dự phòng diễn giả</Badge>
                          ) : null}
                          {item.application?.approval_priority_overridden ? (
                            <Badge tone="outline">Đã override ưu tiên</Badge>
                          ) : null}
                          <ApplicantAttendanceBadge
                            applicantId={item.applicant.id}
                            attendance={item.applicant_attendance}
                          />
                          {item.applicant.status !== 'active' ? (
                            <Badge tone="destructive">
                              {item.applicant.status === 'deactivated'
                                ? 'Tài khoản đã đóng'
                                : 'Tài khoản bị khóa'}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td>
                        <Link
                          to={`/admin/events/${item.event.id}`}
                          className="font-medium link-underline"
                        >
                          {item.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          Đã duyệt: {item.event.registered_count}/{item.event.capacity} · Còn{' '}
                          {item.event.seats_remaining} chỗ
                          {(item.event.extra_registered_count ?? 0) > 0
                            ? ` (+${item.event.extra_registered_count} bổ sung)`
                            : ''}
                        </div>
                      </td>
                      <td className="text-xs text-muted cell-max-280">
                        {reasonPreview || 'Đăng ký trực tiếp (phiên bản trước)'}
                      </td>
                      <td className="text-xs text-muted tabular-nums">
                        <div>{formatEventDateTime(item.applied_at)}</div>
                        {livePendingAge ? (
                          <div className="mt-1">Chờ duyệt: {livePendingAge}</div>
                        ) : null}
                        {isStalledLive ? (
                          <div className="mt-1">
                            <Badge tone="destructive">Quá hạn xét duyệt</Badge>
                          </div>
                        ) : null}
                      </td>
                      <td>
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status)}
                        </Badge>
                      </td>
                      <td>
                        <div className="flex flex-col gap-2 cell-min-150">
                          <div className="flex flex-wrap items-center gap-2">
                            {isPendingRow && item.event.status === 'published' ? (
                              canApproveWithOverride ? (
                                <Button
                                  size="sm"
                                  variant="outline"
                                  disabled={approvingId !== null}
                                  onClick={() => openPriorityOverrideModal(item)}
                                >
                                  Duyệt vượt thứ tự
                                </Button>
                              ) : (
                                <Button
                                  size="sm"
                                  variant="primary"
                                  disabled={
                                    !item.review.can_approve ||
                                    isPastOrInactiveEvent ||
                                    approvingId !== null
                                  }
                                  loading={approvingId === item.id}
                                  title={blockedMsg ?? pastRowExplanation ?? undefined}
                                  onClick={() => handleQuickApprove(item)}
                                >
                                  Duyệt nhanh
                                </Button>
                              )
                            ) : null}
                            {canGrantExtraRow ? (
                              <Button
                                size="sm"
                                variant="secondary"
                                disabled={approvingId !== null}
                                onClick={() => openGrantExtraModal(item)}
                              >
                                <PlusCircle size={13} aria-hidden="true" />
                                Cấp suất bổ sung
                              </Button>
                            ) : null}
                            <Link
                              to={`/admin/registrations/${item.id}`}
                              className="btn btn-outline btn-sm"
                            >
                              Xem &amp; xử lý
                            </Link>
                          </div>
                          {pastRowExplanation ? (
                            <span className="text-xs text-muted">{pastRowExplanation}</span>
                          ) : isPendingRow &&
                            item.event.status === 'published' &&
                            !item.review.can_approve &&
                            blockedMsg ? (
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

          {showSelection && effectiveSelectedIds.length > 0 ? (
            <div className="batch-selection-bar" role="region" aria-label="Thanh tác vụ xử lý hàng loạt">
              <div className="batch-selection-summary">
                <strong>
                  Đã chọn <span className="tabular-nums">{effectiveSelectedIds.length}</span> đơn
                </strong>
                {singleEventSummary ? (
                  <span className="text-muted">
                    · Sự kiện: <strong>{singleEventSummary.title}</strong>
                  </span>
                ) : null}
                {mixedEvents ? (
                  <span className="text-destructive">
                    · Các đơn đang chọn thuộc {selectedEventIds.length} sự kiện khác nhau — vui
                    lòng chỉ chọn đơn trong cùng một sự kiện để xử lý hàng loạt.
                  </span>
                ) : null}
              </div>
              <div className="batch-selection-actions">
                <Button
                  size="sm"
                  variant="primary"
                  disabled={mixedEvents || !singleEventSummary}
                  onClick={() => setBatchDecision('approve')}
                >
                  <Check size={14} aria-hidden="true" />
                  Duyệt đã chọn ({effectiveSelectedIds.length})
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  disabled={mixedEvents || !singleEventSummary}
                  onClick={() => setBatchDecision('reject')}
                >
                  <X size={14} aria-hidden="true" />
                  Từ chối đã chọn ({effectiveSelectedIds.length})
                </Button>
                <Button size="sm" variant="secondary" onClick={clearSelection}>
                  Bỏ chọn
                </Button>
              </div>
            </div>
          ) : null}

          <Pagination
            meta={result.meta}
            onPageChange={(nextPage) => updateParam({ page: String(nextPage) })}
          />
        </>
      )}

      {singleEventSummary ? (
        <BatchReviewModal
          open={batchDecision !== null}
          decision={batchDecision ?? 'approve'}
          eventId={singleEventSummary.id}
          eventTitle={singleEventSummary.title}
          registrationIds={effectiveSelectedIds}
          generalSelectedCount={generalSelectedCount}
          extraSlotSelectedCount={extraSlotSelectedCount}
          capacity={singleEventSummary.capacity}
          generalRegisteredCount={
            singleEventSummary.general_registered_count ?? singleEventSummary.registered_count
          }
          onClose={() => setBatchDecision(null)}
          onSuccess={(res) => {
            void handleBatchSuccess(res);
          }}
          onConflictRefresh={() => {
            void load();
          }}
        />
      ) : null}

      <Modal
        open={priorityModal !== null}
        title="Xác nhận duyệt vượt thứ tự ưu tiên"
        onClose={() => !overrideSubmitting && setPriorityModal(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setPriorityModal(null)}
              disabled={overrideSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="priority-override-queue-form"
              loading={overrideSubmitting}
            >
              Xác nhận phê duyệt vượt thứ tự
            </Button>
          </>
        }
      >
        <form
          id="priority-override-queue-form"
          className="form-stack"
          onSubmit={handlePriorityOverrideSubmit}
          noValidate
        >
          {overrideFormError ? <Alert tone="destructive">{overrideFormError}</Alert> : null}
          <Alert tone="warning">
            Ứng viên <strong>{priorityModal?.item.applicant.name}</strong>
            {priorityModal?.priorityRank ? ` đang ở hạng #${priorityModal.priorityRank}` : ''}
            {priorityModal?.aheadCount
              ? ` (còn ${priorityModal.aheadCount} ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt)`
              : ''}
            . Quyết định này và lý do bắt buộc sẽ được lưu vĩnh viễn vào nhật ký kiểm toán ưu tiên.
          </Alert>
          <TextareaField
            id="queue-override-reason"
            label="Lý do duyệt vượt thứ tự ưu tiên"
            required
            rows={3}
            placeholder="VD: Diễn giả khách mời từ đối tác học thuật cần xác nhận lịch bay trước..."
            value={overrideReason}
            onChange={(e) => {
              setOverrideReason(e.target.value);
              if (overrideFieldErrors.override_reason) {
                setOverrideFieldErrors((prev) => ({ ...prev, override_reason: '' }));
              }
            }}
            error={overrideFieldErrors.override_reason || undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự."
          />
          <TextareaField
            id="queue-override-review-note"
            label="Ghi chú phê duyệt gửi người nộp (tùy chọn)"
            rows={2}
            value={overrideReviewNote}
            onChange={(e) => {
              setOverrideReviewNote(e.target.value);
              if (overrideFieldErrors.review_note) {
                setOverrideFieldErrors((prev) => ({ ...prev, review_note: '' }));
              }
            }}
            error={overrideFieldErrors.review_note || undefined}
            hint={`Tối đa ${REVIEW_NOTE_MAX} ký tự.`}
          />
        </form>
      </Modal>

      <Modal
        open={grantTarget !== null}
        title="Cấp suất bổ sung đích danh"
        onClose={() => !grantSubmitting && setGrantTarget(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantTarget(null)}
              disabled={grantSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="queue-grant-extra-form"
              loading={grantSubmitting}
            >
              Xác nhận cấp suất bổ sung
            </Button>
          </>
        }
      >
        <form
          id="queue-grant-extra-form"
          className="form-stack"
          onSubmit={handleGrantExtraSubmit}
          noValidate
        >
          <Alert tone="info">{EXTRA_SLOT_PENDING_NOTICE}</Alert>
          {grantTarget ? (
            <p className="text-sm text-muted m-0">
              Ứng viên: <strong>{grantTarget.applicant.name}</strong> ({grantTarget.applicant.email})
              · Sự kiện: <strong>{grantTarget.event.title}</strong>
            </p>
          ) : null}
          <TextareaField
            id="queue-grant-extra-reason"
            label="Lý do cấp suất bổ sung"
            required
            rows={3}
            placeholder="Nhập lý do cấp suất bổ sung riêng (1 đến 500 ký tự)..."
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantError) setGrantError(null);
            }}
            error={grantError ?? undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự (chỉ lưu nội bộ cho Admin)."
          />
        </form>
      </Modal>
    </div>
  );
}
