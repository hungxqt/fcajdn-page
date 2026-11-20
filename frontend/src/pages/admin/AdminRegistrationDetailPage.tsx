import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  Calendar,
  CheckCircle2,
  Mail,
  PlusCircle,
  RotateCcw,
  User as UserIcon,
  XCircle,
} from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  eventStatusLabel,
  EXTRA_SLOT_PENDING_NOTICE,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatEventDateTime,
  formatPendingAge,
  promotionModeLabel,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars, REVIEW_NOTE_MAX, validateReviewNote } from '../../lib/validation';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminRegistrationView,
  ExtraSlotAllocationView,
  GrantExtraSlotsResult,
} from '../../types/api';

export function AdminRegistrationDetailPage() {
  const { registrationId } = useParams<{ registrationId: string }>();
  const user = useSafeAuthUser();

  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  useDocumentTitle(
    registration ? `Đơn tham dự: ${registration.applicant.name}` : 'Chi tiết đơn đăng ký',
  );

  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);

  const [submitting, setSubmitting] = useState<'approve' | 'reject' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  // Priority Override Modal (API-50)
  const [priorityModalOpen, setPriorityModalOpen] = useState(false);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReasonError, setOverrideReasonError] = useState<string | null>(null);
  const [overrideModalError, setOverrideModalError] = useState<string | null>(null);
  const [overrideRankHint, setOverrideRankHint] = useState<{
    rank: number | null;
    ahead: number | null;
  }>({ rank: null, ahead: null });

  // Grant Extra Slot Modal (API-86)
  const [grantModalOpen, setGrantModalOpen] = useState(false);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  // Revoke Extra Slot Modal (API-88)
  const [revokeModalOpen, setRevokeModalOpen] = useState(false);
  const [revokeReason, setRevokeReason] = useState('');
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revokeSubmitting, setRevokeSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());

  const load = useCallback(async () => {
    if (!registrationId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}`,
      );
      setRegistration(res);
      setNowMs(Date.now());
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [registrationId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const openPriorityModal = (rank?: number | null, ahead?: number | null) => {
    setOverrideRankHint({
      rank: rank ?? registration?.priority_rank ?? null,
      ahead: ahead ?? registration?.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReasonError(null);
    setOverrideModalError(null);
    setPriorityModalOpen(true);
  };

  const handleApprove = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setApproveNoteError(null);

    const errMsg = validateReviewNote(approveNote, false);
    if (errMsg) {
      setApproveNoteError(errMsg);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: trimmedNote ? { review_note: trimmedNote } : {},
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setActionSuccess(
        'Đã phê duyệt đơn đăng ký tham dự. Người nộp đã được ghi nhận giữ chỗ và thông báo email đã được gửi.',
      );
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? registration.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? registration.ahead_count ?? null;
        openPriorityModal(rank, ahead);
        void load();
        return;
      }
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
    setOverrideReasonError(null);
    setOverrideModalError(null);

    const cleanOverride = overrideReason.trim();
    const overrideLen = countChars(cleanOverride);
    if (overrideLen < 1 || overrideLen > 500) {
      setOverrideReasonError('Vui lòng nhập lý do duyệt vượt thứ tự ưu tiên (1 đến 500 ký tự).');
      return;
    }

    const noteErr = validateReviewNote(approveNote, false);
    if (noteErr) {
      setApproveNoteError(noteErr);
      setOverrideModalError(noteErr);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanOverride,
            ...(trimmedNote ? { review_note: trimmedNote } : {}),
          },
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setPriorityModalOpen(false);
      setActionSuccess(
        'Đã phê duyệt vượt thứ tự ưu tiên và lưu vào nhật ký kiểm toán. Vé tham dự đã được phát hành.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.override_reason) {
        setOverrideReasonError(fields.override_reason);
      }
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setOverrideModalError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleReject = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setRejectNoteError(null);

    const errMsg = validateReviewNote(rejectNote, true);
    if (errMsg) {
      setRejectNoteError(errMsg);
      return;
    }

    setSubmitting('reject');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: rejectNote.trim() },
        },
      );
      setRegistration(updated);
      setRejectNote('');
      setActionSuccess('Đã từ chối đơn đăng ký tham dự.');
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRejectNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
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
        `/api/v1/admin/events/${encodeURIComponent(registration.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [registration.id],
            grant_reason: cleanReason,
          },
        },
      );
      setGrantModalOpen(false);
      setGrantReason('');
      setActionSuccess(
        'Đã cấp suất bổ sung đích danh cho đơn đang chờ duyệt. Hãy nhấn Phê duyệt đơn bên dưới để xác nhận chỗ và cấp vé.',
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

  const handleRevokeExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const allocId = registration?.extra_slot?.allocation_id;
    if (!registration || !allocId) return;
    const cleanReason = revokeReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setRevokeError('Vui lòng nhập lý do thu hồi suất bổ sung (1 đến 500 ký tự).');
      return;
    }

    setRevokeSubmitting(true);
    setRevokeError(null);
    try {
      await apiFetch<ExtraSlotAllocationView>(
        `/api/v1/admin/extra-slots/${encodeURIComponent(allocId)}/revoke`,
        {
          method: 'POST',
          body: { reason: cleanReason },
        },
      );
      setRevokeModalOpen(false);
      setRevokeReason('');
      setActionSuccess(
        'Đã thu hồi suất bổ sung đích danh. Đơn vẫn giữ trạng thái chờ duyệt và quay lại thứ tự ưu tiên trên sức chứa chung.',
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setRevokeError(fields.reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setRevokeSubmitting(false);
    }
  };

  if (loading && !registration) {
    return <LoadingState label="Đang tải chi tiết đơn đăng ký..." />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm w-fit">
          <ArrowLeft size={14} />
          <span>Quay lại hàng chờ duyệt</span>
        </Link>
        <Alert
          tone="destructive"
          title="Không tải được chi tiết đơn đăng ký"
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              Thử lại
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!registration) {
    return <EmptyState title="Không tìm thấy đơn đăng ký" />;
  }

  const effectiveStatus = computeEffectiveRegistrationStatus(
    registration.status,
    registration.event.status,
    registration.event.starts_at,
    registration.effective_status,
    nowMs,
  );
  const eventStartsMs = new Date(registration.event.starts_at).getTime();
  const isPastOrInactiveEvent =
    effectiveStatus === 'application_expired' ||
    effectiveStatus === 'waitlist_expired' ||
    effectiveStatus === 'event_completed' ||
    effectiveStatus === 'event_cancelled' ||
    registration.event.status !== 'published' ||
    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

  // Never mark past/started/completed/cancelled applications as stalled
  const isStalledLive = Boolean(
    registration.is_stalled && registration.status === 'pending' && !isPastOrInactiveEvent,
  );
  const livePendingAge =
    !isPastOrInactiveEvent && registration.status === 'pending'
      ? formatPendingAge(registration.pending_age_seconds)
      : null;

  const resolvedCategory =
    registration.queue_category ??
    (registration.extra_slot || registration.capacity_source === 'targeted_extra'
      ? 'targeted_extra'
      : registration.application?.waitlisted_at
        ? 'promoted_waitlist'
        : 'direct_pending');
  const promoModeText = promotionModeLabel(registration.application?.promotion_mode);
  const confirmedSourceText = capacitySourceLabel(registration.capacity_source);

  const blockedLabel = approveBlockedReasonLabel(registration.review.approve_blocked_reason);
  const approveCharCount = countChars(approveNote.trim());
  const rejectCharCount = countChars(rejectNote.trim());
  const canReviewPendingPublished =
    registration.status === 'pending' && registration.event.status === 'published';

  const canApproveWithPriorityOverride = Boolean(
    canReviewPendingPublished &&
      !isPastOrInactiveEvent &&
      !registration.review.can_approve &&
      registration.review.can_approve_with_priority_override,
  );

  const isOwnApplication =
    Boolean(user && user.id === registration.applicant.id) ||
    registration.review.approve_blocked_reason === 'own_application';

  const extraSlotEffectiveStatus =
    registration.extra_slot?.effective_status ?? registration.extra_slot?.status ?? null;
  const hasActiveAllocatedExtraSlot =
    extraSlotEffectiveStatus === 'allocated' && !isPastOrInactiveEvent;
  const canGrantExtraSlot = Boolean(
    registration.status === 'pending' &&
      !isPastOrInactiveEvent &&
      registration.applicant.status === 'active' &&
      !isOwnApplication &&
      !hasActiveAllocatedExtraSlot &&
      extraSlotEffectiveStatus !== 'consumed',
  );
  const canRevokeExtraSlot = Boolean(
    registration.status === 'pending' &&
      registration.extra_slot &&
      hasActiveAllocatedExtraSlot &&
      !isOwnApplication,
  );

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm">
          <ArrowLeft size={14} />
          <span>Quay lại hàng chờ duyệt</span>
        </Link>
        <Link to={`/admin/events/${registration.event.id}`} className="btn btn-outline btn-sm">
          Xem chi tiết sự kiện
        </Link>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col gap-2">
            <div className="pill-balance-row">
              <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                {registrationStatusLabel(effectiveStatus, registration.status)}
              </Badge>
              <Badge tone="outline">Sự kiện: {eventStatusLabel(registration.event.status)}</Badge>
              <Badge tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'neutral'}>
                {queueCategoryLabel(resolvedCategory)}
                {resolvedCategory === 'promoted_waitlist' &&
                registration.application?.original_waitlist_position
                  ? ` (#${registration.application.original_waitlist_position})`
                  : ''}
              </Badge>
              {confirmedSourceText && registration.status === 'registered' ? (
                <Badge tone="outline">Nguồn chỗ: {confirmedSourceText}</Badge>
              ) : null}
              {!isPastOrInactiveEvent &&
              registration.status === 'pending' &&
              typeof registration.priority_rank === 'number' ? (
                <Badge tone="ink" className="tabular-nums">
                  Ưu tiên #{registration.priority_rank}
                </Badge>
              ) : null}
              {isStalledLive ? <Badge tone="destructive">Quá hạn xét duyệt</Badge> : null}
            </div>
            <h1 className="page-title page-title-sm">
              Đơn tham dự sự kiện: {registration.event.title}
            </h1>
            <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums">
              <span>Nộp đơn: {formatEventDateTime(registration.applied_at)}</span>
              {livePendingAge ? <span>Thời gian chờ duyệt: {livePendingAge}</span> : null}
              <span>
                Xác nhận chỗ:{' '}
                {registration.registered_at
                  ? formatEventDateTime(registration.registered_at)
                  : '—'}
              </span>
              {registration.cancelled_at ? (
                <span>Hủy/rút đơn: {formatEventDateTime(registration.cancelled_at)}</span>
              ) : null}
            </div>
          </div>
        </div>
      </Card>

      {effectiveStatus === 'application_expired' ? (
        <Alert tone="warning" title="Sự kiện đã bắt đầu — đơn đã hết hạn xử lý">
          Sự kiện đã qua thời gian bắt đầu nên không thể phê duyệt hoặc cấp suất bổ sung thêm người
          tham dự. Bạn vẫn có thể từ chối đơn này kèm ghi chú nếu muốn đóng hồ sơ.
        </Alert>
      ) : null}

      {registration.status === 'pending' && registration.event.status !== 'published' ? (
        <Alert tone="info" title="Sự kiện không còn ở trạng thái đang mở">
          Sự kiện hiện đang ở trạng thái {eventStatusLabel(registration.event.status).toLowerCase()}
          , các thao tác phê duyệt, cấp suất bổ sung và từ chối hiện không khả dụng.
        </Alert>
      ) : null}

      {canReviewPendingPublished && registration.review.approve_blocked_reason === 'own_application' ? (
        <Alert tone="warning" title="Không thể tự duyệt đơn của chính mình">
          Bạn là người nộp đơn này. Vui lòng nhờ quản trị viên khác xem xét phê duyệt hoặc từ chối.
        </Alert>
      ) : null}

      {canReviewPendingPublished &&
      registration.review.approve_blocked_reason === 'applicant_not_active' ? (
        <Alert tone="warning" title="Tài khoản người nộp đang bị tạm khóa">
          Không thể phê duyệt đơn cho tài khoản không hoạt động, nhưng bạn vẫn có thể từ chối đơn
          kèm ghi chú.
        </Alert>
      ) : null}

      {canReviewPendingPublished && registration.review.approve_blocked_reason === 'event_full' ? (
        <Alert tone="warning" title="Sự kiện đã hết chỗ">
          Sự kiện đã đạt sức chứa tối đa ({registration.event.registered_count}/
          {registration.event.capacity}). Bạn không thể phê duyệt trên sức chứa thường trừ khi có chỗ
          trống hoặc cấp suất bổ sung riêng cho ứng viên này, nhưng vẫn có thể từ chối đơn kèm ghi
          chú.
        </Alert>
      ) : null}

      {canApproveWithPriorityOverride ? (
        <Alert
          tone="warning"
          title="Đang có ứng viên hợp lệ nộp sớm hơn phía trước"
          action={
            <Button
              size="sm"
              variant="outline"
              disabled={submitting !== null}
              onClick={() => openPriorityModal()}
            >
              Duyệt vượt thứ tự ưu tiên
            </Button>
          }
        >
          Ứng viên này đang xếp hạng{' '}
          <strong>#{registration.priority_rank ?? '—'}</strong>
          {(registration.ahead_count ?? 0) > 0
            ? ` (còn ${registration.ahead_count} ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt trên sức chứa chung)`
            : ''}
          . Hãy xét duyệt đơn đầu hàng trước, hoặc xác nhận duyệt vượt thứ tự kèm lý do kiểm toán.
        </Alert>
      ) : null}

      <div className="grid-2">
        <Card>
          <h2 className="card-subtitle">Thông tin người nộp</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex items-center gap-2 flex-wrap">
              <UserIcon size={15} />
              <span className="font-medium">{registration.applicant.name}</span>
              <Badge tone={registration.applicant.status === 'active' ? 'ink' : 'destructive'}>
                {registration.applicant.status === 'active' ? 'Hoạt động' : 'Tạm khóa'}
              </Badge>
            </div>
            <div className="flex items-center gap-2 text-muted">
              <Mail size={15} />
              <span>{registration.applicant.email}</span>
            </div>
            <div>
              <ApplicantAttendanceBadge
                applicantId={registration.applicant.id}
                attendance={registration.applicant_attendance}
              />
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="card-subtitle">Tình trạng sức chứa sự kiện</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex items-center gap-2 text-muted">
              <Calendar size={15} />
              <span>Bắt đầu: {formatEventDateTime(registration.event.starts_at)}</span>
            </div>
            <div className="tabular-nums">
              <strong>Đã xác nhận:</strong> {registration.event.registered_count} /{' '}
              {registration.event.capacity} · <strong>Chỗ còn lại:</strong>{' '}
              {registration.event.seats_remaining}
            </div>
            {(registration.event.extra_registered_count ?? 0) > 0 ||
            (registration.event.active_allocated_extra_count ?? 0) > 0 ? (
              <div className="text-xs text-muted tabular-nums">
                Suất bổ sung đã xác nhận: {registration.event.extra_registered_count ?? 0} · Suất bổ
                sung đang mở chờ duyệt: {registration.event.active_allocated_extra_count ?? 0}
              </div>
            ) : null}
            {registration.event.open_general_review_slots !== undefined ? (
              <div className="text-xs text-muted tabular-nums">
                Đơn chờ duyệt chung hợp lệ: {registration.event.eligible_general_pending_count ?? 0}{' '}
                · Slot xem xét trống: {registration.event.open_general_review_slots}
              </div>
            ) : null}
          </div>
        </Card>
      </div>

      {(registration.extra_slot || registration.status === 'pending') ? (
        <Card>
          <div className="flex items-start justify-between gap-4 flex-wrap">
            <div className="flex flex-col gap-2">
              <h2 className="card-subtitle mb-0">Suất bổ sung đích danh</h2>
              {registration.extra_slot ? (
                <div className="flex flex-col gap-1 text-sm">
                  <div className="flex items-center gap-2 flex-wrap">
                    <Badge tone={extraSlotStatusBadgeTone(extraSlotEffectiveStatus ?? '')}>
                      {extraSlotStatusLabel(extraSlotEffectiveStatus ?? '')}
                    </Badge>
                    <span className="text-xs text-muted tabular-nums">
                      Cấp lúc {formatEventDateTime(registration.extra_slot.granted_at)}
                    </span>
                  </div>
                  <div className="text-xs text-secondary pre-wrap-break mt-1">
                    <strong>Lý do cấp:</strong> {registration.extra_slot.grant_reason}
                  </div>
                  {hasActiveAllocatedExtraSlot && registration.status === 'pending' ? (
                    <div className="text-xs text-subtle mt-1">
                      {EXTRA_SLOT_PENDING_NOTICE}
                    </div>
                  ) : registration.extra_slot.status === 'allocated' && isPastOrInactiveEvent ? (
                    <div className="text-xs text-subtle mt-1">
                      Suất bổ sung chưa sử dụng đã hết hạn khi sự kiện bắt đầu/đóng và không thể
                      tiêu thụ hoặc thu hồi.
                    </div>
                  ) : null}
                </div>
              ) : (
                <p className="text-xs text-muted m-0">
                  Đơn này hiện đang xét trên sức chứa thường. Nếu sự kiện đã đầy nhưng cần bổ sung
                  suất đích danh cho ứng viên, bạn có thể cấp suất bổ sung riêng trước khi phê duyệt.
                </p>
              )}
            </div>

            <div className="flex flex-col items-end gap-1">
              {registration.extra_slot &&
              (registration.extra_slot.status === 'allocated' ||
                extraSlotEffectiveStatus === 'allocated') ? (
                <>
                  <Button
                    size="sm"
                    variant="destructive-outline"
                    disabled={!canRevokeExtraSlot || submitting !== null}
                    onClick={() => {
                      setRevokeReason('');
                      setRevokeError(null);
                      setRevokeModalOpen(true);
                    }}
                  >
                    <RotateCcw size={14} aria-hidden="true" />
                    Thu hồi suất bổ sung
                  </Button>
                  {isOwnApplication ? (
                    <span className="text-xs text-subtle">
                      Không thể tự thu hồi suất của chính mình.
                    </span>
                  ) : isPastOrInactiveEvent ? (
                    <span className="text-xs text-subtle">
                      Suất bổ sung đã hết hạn khi sự kiện bắt đầu/đóng.
                    </span>
                  ) : null}
                </>
              ) : registration.status === 'pending' ? (
                <>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={!canGrantExtraSlot || submitting !== null}
                    onClick={() => {
                      setGrantReason('');
                      setGrantError(null);
                      setGrantModalOpen(true);
                    }}
                  >
                    <PlusCircle size={14} aria-hidden="true" />
                    Cấp suất bổ sung
                  </Button>
                  {isPastOrInactiveEvent ? (
                    <span className="text-xs text-subtle">
                      Sự kiện đã bắt đầu hoặc đã đóng nên không thể cấp suất bổ sung.
                    </span>
                  ) : isOwnApplication ? (
                    <span className="text-xs text-subtle">
                      Không thể tự cấp suất bổ sung cho chính mình.
                    </span>
                  ) : null}
                </>
              ) : null}
            </div>
          </div>
        </Card>
      ) : null}

      <Card>
        <h2 className="card-subtitle">Lý do tham gia sự kiện &amp; Nguồn gốc hồ sơ</h2>
        {registration.application ? (
          <p className="m-0 pre-wrap-break leading-relaxed">
            {registration.application.reason}
          </p>
        ) : (
          <p className="text-muted m-0">
            Đăng ký trực tiếp (phiên bản trước) — không có hồ sơ lý do tham gia.
          </p>
        )}
        {registration.application?.source_type === 'speaker_fallback' ? (
          <p className="text-sm mt-3 mb-0">
            <strong>Nguồn:</strong> dự phòng từ đơn trình bày bị từ chối
            {registration.application.source_speaker_submission_id ? (
              <>
                {' '}
                (
                <Link
                  to={`/admin/submissions/${registration.application.source_speaker_submission_id}`}
                  className="link-underline"
                >
                  xem đơn trình bày
                </Link>
                )
              </>
            ) : null}
            .
          </p>
        ) : null}
        {registration.application?.waitlisted_at ? (
          <div className="text-sm mt-3 flex flex-col gap-1">
            <div>
              <strong>Vào danh sách chờ:</strong>{' '}
              {formatEventDateTime(registration.application.waitlisted_at)}
              {registration.application.original_waitlist_position
                ? ` (vị trí FIFO gốc #${registration.application.original_waitlist_position})`
                : ''}
            </div>
            {registration.application.promoted_at ? (
              <div>
                <strong>Chuyển sang chờ duyệt:</strong>{' '}
                {formatEventDateTime(registration.application.promoted_at)} ·{' '}
                {promoModeText ? `${promoModeText} · ` : ''}
                {registration.application.promoted_by
                  ? `bởi ${registration.application.promoted_by.name}`
                  : 'tự động theo thứ tự FIFO'}
              </div>
            ) : null}
            {registration.application.promotion_override_reason ? (
              <div>
                <strong>Lý do ưu tiên ngoại lệ danh sách chờ:</strong>{' '}
                {registration.application.promotion_override_reason}
              </div>
            ) : null}
            {registration.status === 'pending' ? (
              <Alert tone="info">
                Đơn được chuyển từ danh sách chờ không tự động giữ chỗ. Suất tham dự chỉ được xác
                nhận khi Admin phê duyệt.
              </Alert>
            ) : null}
          </div>
        ) : null}
        {registration.application?.approval_priority_overridden ? (
          <div className="text-sm mt-3 note-box">
            <div>
              <strong>Kiểm toán duyệt vượt thứ tự ưu tiên:</strong> Đã duyệt tại hạng ưu tiên #
              {registration.application.approval_priority_rank_at_decision ?? '—'}
            </div>
            {registration.application.approval_override_reason ? (
              <div className="mt-1">
                <strong>Lý do override ưu tiên duyệt:</strong>{' '}
                {registration.application.approval_override_reason}
              </div>
            ) : null}
          </div>
        ) : null}
      </Card>

      {registration.status !== 'pending' ? (
        <Card>
          <h2 className="card-subtitle">Kết quả xử lý</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div>
              <strong>Trạng thái hiện tại:</strong>{' '}
              {registrationStatusLabel(effectiveStatus, registration.status)}
            </div>
            {confirmedSourceText ? (
              <div>
                <strong>Sổ cái ghi nhận:</strong> {confirmedSourceText}
              </div>
            ) : null}
            {registration.application?.reviewed_by ? (
              <div>
                <strong>Người duyệt:</strong> {registration.application.reviewed_by.name}
              </div>
            ) : null}
            {registration.application?.reviewed_at ? (
              <div>
                <strong>Thời gian xử lý:</strong>{' '}
                {formatEventDateTime(registration.application.reviewed_at)}
              </div>
            ) : null}
            {registration.application?.review_note ? (
              <div className="mt-2">
                <strong>Ghi chú xét duyệt:</strong>
                <p className="text-muted mt-1 m-0 pre-wrap-break">
                  {registration.application.review_note}
                </p>
              </div>
            ) : (
              <div className="text-muted">Không có ghi chú xét duyệt.</div>
            )}
          </div>
        </Card>
      ) : canReviewPendingPublished ? (
        <div className="grid-2">
          <Card>
            <div className="flex items-center gap-2 mb-3">
              <CheckCircle2 size={18} />
              <h2 className="card-subtitle-inline">Phê duyệt đơn tham dự</h2>
            </div>
            <p className="text-xs text-muted mb-3">
              {hasActiveAllocatedExtraSlot
                ? 'Phê duyệt sẽ tiêu thụ suất bổ sung riêng đã cấp cho ứng viên này, xác nhận chỗ tham dự và cấp vé QR.'
                : `Phê duyệt sẽ giữ 1 chỗ tham dự thường cho người nộp (${registration.event.seats_remaining} chỗ còn lại) và gửi email xác nhận.`}
            </p>
            <div className="flex flex-col gap-3">
              <TextareaField
                id="approve-review-note"
                label="Ghi chú phê duyệt (tùy chọn)"
                rows={4}
                placeholder="VD: Rất vui được chào đón bạn tham gia sự kiện..."
                value={approveNote}
                disabled={
                  (!registration.review.can_approve && !canApproveWithPriorityOverride) ||
                  isPastOrInactiveEvent ||
                  submitting !== null
                }
                error={approveNoteError ?? undefined}
                hint={`Tối đa ${REVIEW_NOTE_MAX} ký tự (${approveCharCount}/${REVIEW_NOTE_MAX}).`}
                onChange={(e) => {
                  setApproveNote(e.target.value);
                  if (approveNoteError) setApproveNoteError(null);
                }}
              />
              {!registration.review.can_approve && blockedLabel ? (
                <p className="text-xs text-muted m-0">{blockedLabel}</p>
              ) : null}
              <div className="flex items-center gap-2 flex-wrap">
                <Button
                  variant="primary"
                  disabled={
                    !registration.review.can_approve ||
                    isPastOrInactiveEvent ||
                    submitting !== null
                  }
                  loading={submitting === 'approve' && !priorityModalOpen}
                  onClick={handleApprove}
                >
                  Phê duyệt đơn
                </Button>
                {canApproveWithPriorityOverride ? (
                  <Button
                    variant="outline"
                    disabled={submitting !== null}
                    onClick={() => openPriorityModal()}
                  >
                    Duyệt vượt thứ tự ưu tiên
                  </Button>
                ) : null}
              </div>
            </div>
          </Card>

          <Card>
            <div className="flex items-center gap-2 mb-3">
              <XCircle size={18} />
              <h2 className="card-subtitle-inline">Từ chối đơn tham dự</h2>
            </div>
            <p className="text-xs text-muted mb-3">
              Vui lòng nêu rõ lý do từ chối để người nộp có thể điều chỉnh nếu muốn nộp lại sau.
            </p>
            <div className="flex flex-col gap-3">
              <TextareaField
                id="reject-review-note"
                label="Lý do từ chối"
                required
                rows={4}
                placeholder="VD: Số lượng chỗ cho nhóm chủ đề này đã đủ..."
                value={rejectNote}
                disabled={!registration.review.can_reject || submitting !== null}
                error={rejectNoteError ?? undefined}
                hint={`Bắt buộc 1-${REVIEW_NOTE_MAX} ký tự (${rejectCharCount}/${REVIEW_NOTE_MAX}).`}
                onChange={(e) => {
                  setRejectNote(e.target.value);
                  if (rejectNoteError) setRejectNoteError(null);
                }}
              />
              <Button
                variant="destructive"
                disabled={!registration.review.can_reject || submitting !== null}
                loading={submitting === 'reject'}
                onClick={handleReject}
              >
                Từ chối đơn
              </Button>
            </div>
          </Card>
        </div>
      ) : null}

      <Modal
        open={priorityModalOpen}
        title="Xác nhận duyệt vượt thứ tự ưu tiên"
        onClose={() => submitting === null && setPriorityModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setPriorityModalOpen(false)}
              disabled={submitting !== null}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="detail-priority-override-form"
              loading={submitting === 'approve'}
            >
              Xác nhận phê duyệt vượt thứ tự
            </Button>
          </>
        }
      >
        <form
          id="detail-priority-override-form"
          className="form-stack"
          onSubmit={handlePriorityOverrideSubmit}
          noValidate
        >
          {overrideModalError ? <Alert tone="destructive">{overrideModalError}</Alert> : null}
          <Alert tone="warning">
            Ứng viên <strong>{registration.applicant.name}</strong>
            {overrideRankHint.rank ? ` đang xếp hạng #${overrideRankHint.rank}` : ''}
            {overrideRankHint.ahead
              ? ` (còn ${overrideRankHint.ahead} ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt)`
              : ''}
            . Lý do duyệt vượt thứ tự sẽ được lưu bất biến vào nhật ký kiểm toán.
          </Alert>
          <TextareaField
            id="detail-priority-override-reason"
            label="Lý do duyệt vượt thứ tự ưu tiên"
            required
            rows={3}
            placeholder="Nhập lý do duyệt vượt thứ tự ưu tiên (1 đến 500 ký tự)..."
            value={overrideReason}
            onChange={(e) => {
              setOverrideReason(e.target.value);
              if (overrideReasonError) setOverrideReasonError(null);
            }}
            error={overrideReasonError ?? undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự."
          />
        </form>
      </Modal>

      <Modal
        open={grantModalOpen}
        title="Cấp suất bổ sung đích danh"
        onClose={() => !grantSubmitting && setGrantModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantModalOpen(false)}
              disabled={grantSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="detail-grant-extra-form"
              loading={grantSubmitting}
            >
              Xác nhận cấp suất bổ sung
            </Button>
          </>
        }
      >
        <form
          id="detail-grant-extra-form"
          className="form-stack"
          onSubmit={handleGrantExtraSubmit}
          noValidate
        >
          <Alert tone="info">{EXTRA_SLOT_PENDING_NOTICE}</Alert>
          <TextareaField
            id="detail-grant-extra-reason"
            label="Lý do cấp suất bổ sung"
            required
            rows={3}
            placeholder="Nhập lý do cấp suất bổ sung riêng cho ứng viên (1 đến 500 ký tự)..."
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantError) setGrantError(null);
            }}
            error={grantError ?? undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự (lưu kiểm toán nội bộ)."
          />
        </form>
      </Modal>

      <Modal
        open={revokeModalOpen}
        title="Thu hồi suất bổ sung đích danh"
        onClose={() => !revokeSubmitting && setRevokeModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setRevokeModalOpen(false)}
              disabled={revokeSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="detail-revoke-extra-form"
              variant="destructive"
              loading={revokeSubmitting}
            >
              Xác nhận thu hồi suất
            </Button>
          </>
        }
      >
        <form
          id="detail-revoke-extra-form"
          className="form-stack"
          onSubmit={handleRevokeExtraSubmit}
          noValidate
        >
          <Alert tone="warning">
            Thu hồi suất bổ sung sẽ giữ đơn của <strong>{registration.applicant.name}</strong> ở
            trạng thái chờ duyệt và đưa đơn về tranh sức chứa thường theo mốc nộp gốc.
          </Alert>
          <TextareaField
            id="detail-revoke-extra-reason"
            label="Lý do thu hồi suất bổ sung"
            required
            rows={3}
            placeholder="Nhập lý do thu hồi suất bổ sung (1 đến 500 ký tự)..."
            value={revokeReason}
            onChange={(e) => {
              setRevokeReason(e.target.value);
              if (revokeError) setRevokeError(null);
            }}
            error={revokeError ?? undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự."
          />
        </form>
      </Modal>
    </div>
  );
}
