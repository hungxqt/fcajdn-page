import { useCallback, useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { ArrowLeft, Calendar, CheckCircle2, Mail, User as UserIcon, XCircle } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  computeEffectiveRegistrationStatus,
  eventStatusLabel,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars, REVIEW_NOTE_MAX, validateReviewNote } from '../../lib/validation';
import type { AdminRegistrationView } from '../../types/api';

export function AdminRegistrationDetailPage() {
  const { registrationId } = useParams<{ registrationId: string }>();

  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);

  const [submitting, setSubmitting] = useState<'approve' | 'reject' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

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

  if (loading && !registration) {
    return <LoadingState label="Đang tải chi tiết đơn đăng ký..." />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm" style={{ width: 'fit-content' }}>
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
  );
  const blockedLabel = approveBlockedReasonLabel(registration.review.approve_blocked_reason);
  const approveCharCount = countChars(approveNote.trim());
  const rejectCharCount = countChars(rejectNote.trim());
  const canReviewPendingPublished =
    registration.status === 'pending' && registration.event.status === 'published';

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
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                {registrationStatusLabel(effectiveStatus, registration.status)}
              </Badge>
              <Badge tone="outline">Sự kiện: {eventStatusLabel(registration.event.status)}</Badge>
            </div>
            <h1 className="page-title" style={{ fontSize: 22 }}>
              Đơn tham dự sự kiện: {registration.event.title}
            </h1>
            <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums">
              <span>Nộp đơn: {formatEventDateTime(registration.applied_at)}</span>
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
          Sự kiện đã qua thời gian bắt đầu nên không thể phê duyệt thêm người tham dự. Bạn vẫn có thể
          từ chối đơn này kèm ghi chú nếu muốn đóng hồ sơ.
        </Alert>
      ) : null}

      {registration.status === 'pending' && registration.event.status !== 'published' ? (
        <Alert tone="info" title="Sự kiện không còn ở trạng thái đang mở">
          Sự kiện hiện đang ở trạng thái {eventStatusLabel(registration.event.status).toLowerCase()}
          , các thao tác phê duyệt và từ chối hiện không khả dụng.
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
          {registration.event.capacity}). Bạn không thể phê duyệt trừ khi có chỗ trống, nhưng vẫn có
          thể từ chối đơn kèm ghi chú.
        </Alert>
      ) : null}

      <div className="grid-2">
        <Card>
          <h2 style={{ fontSize: 16, fontWeight: 600, margin: '0 0 12px' }}>Thông tin người nộp</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex items-center gap-2">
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
          </div>
        </Card>

        <Card>
          <h2 style={{ fontSize: 16, fontWeight: 600, margin: '0 0 12px' }}>
            Tình trạng sức chứa sự kiện
          </h2>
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
          </div>
        </Card>
      </div>

      <Card>
        <h2 style={{ fontSize: 16, fontWeight: 600, margin: '0 0 12px' }}>Lý do tham gia sự kiện</h2>
        {registration.application ? (
          <p
            style={{
              margin: 0,
              whiteSpace: 'pre-wrap',
              wordBreak: 'break-word',
              lineHeight: 1.6,
            }}
          >
            {registration.application.reason}
          </p>
        ) : (
          <p className="text-muted" style={{ margin: 0 }}>
            Đăng ký trực tiếp (phiên bản trước) — không có hồ sơ lý do tham gia.
          </p>
        )}
        {registration.application?.source_type === 'speaker_fallback' ? (
          <p className="text-sm mt-3" style={{ marginBottom: 0 }}>
            <strong>Nguồn:</strong> dự phòng từ đơn trình bày bị từ chối
            {registration.application.source_speaker_submission_id ? (
              <>
                {' '}
                (
                <Link to={`/admin/submissions/${registration.application.source_speaker_submission_id}`}>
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
            </div>
            {registration.application.promoted_at ? (
              <div>
                <strong>Chuyển sang chờ duyệt:</strong>{' '}
                {formatEventDateTime(registration.application.promoted_at)} ·{' '}
                {registration.application.promoted_by
                  ? `bởi ${registration.application.promoted_by.name}`
                  : 'tự động theo thứ tự FIFO'}
              </div>
            ) : null}
            {registration.application.promotion_override_reason ? (
              <div>
                <strong>Lý do ưu tiên ngoại lệ:</strong>{' '}
                {registration.application.promotion_override_reason}
              </div>
            ) : null}
            {registration.status === 'pending' ? (
              <Alert tone="info">
                Đơn được chuyển từ danh sách chờ không giữ chỗ. Phê duyệt vẫn kiểm tra lại sức chứa.
              </Alert>
            ) : null}
          </div>
        ) : null}
      </Card>

      {registration.status !== 'pending' ? (
        <Card>
          <h2 style={{ fontSize: 16, fontWeight: 600, margin: '0 0 12px' }}>Kết quả xử lý</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div>
              <strong>Trạng thái hiện tại:</strong>{' '}
              {registrationStatusLabel(effectiveStatus, registration.status)}
            </div>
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
                <p
                  className="text-muted mt-1"
                  style={{ margin: 0, whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}
                >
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
              <h2 style={{ fontSize: 16, fontWeight: 600, margin: 0 }}>Phê duyệt đơn tham dự</h2>
            </div>
            <p className="text-xs text-muted mb-3">
              Phê duyệt sẽ giữ 1 chỗ tham dự cho người nộp ({registration.event.seats_remaining} chỗ
              còn lại) và gửi email xác nhận.
            </p>
            <div className="flex flex-col gap-3">
              <TextareaField
                id="approve-review-note"
                label="Ghi chú phê duyệt (tùy chọn)"
                rows={4}
                placeholder="VD: Rất vui được chào đón bạn tham gia sự kiện..."
                value={approveNote}
                disabled={!registration.review.can_approve || submitting !== null}
                error={approveNoteError ?? undefined}
                hint={`Tối đa ${REVIEW_NOTE_MAX} ký tự (${approveCharCount}/${REVIEW_NOTE_MAX}).`}
                onChange={(e) => {
                  setApproveNote(e.target.value);
                  if (approveNoteError) setApproveNoteError(null);
                }}
              />
              {!registration.review.can_approve && blockedLabel ? (
                <p className="text-xs text-muted" style={{ margin: 0 }}>
                  {blockedLabel}
                </p>
              ) : null}
              <Button
                variant="primary"
                disabled={!registration.review.can_approve || submitting !== null}
                loading={submitting === 'approve'}
                onClick={handleApprove}
              >
                Phê duyệt đơn
              </Button>
            </div>
          </Card>

          <Card>
            <div className="flex items-center gap-2 mb-3">
              <XCircle size={18} />
              <h2 style={{ fontSize: 16, fontWeight: 600, margin: 0 }}>Từ chối đơn tham dự</h2>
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
    </div>
  );
}
