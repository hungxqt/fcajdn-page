import { Link } from 'react-router-dom';
import { ArrowLeft, Calendar, Mail, User as UserIcon } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import {
  eventStatusLabel,
  formatEventDateTime,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationOverview({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration, actionSuccess, actionError, openPriorityModal, submitting } = c;
  const { effectiveStatus, resolvedCategory, confirmedSourceText, isPastOrInactiveEvent,
    isStalledLive, livePendingAge, canApproveWithPriorityOverride, canReviewPendingPublished } = d;
  if (!registration) return null;
  return (
    <>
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
    </>
  );
}
