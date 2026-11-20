import { Link } from 'react-router-dom';
import { PlusCircle, RotateCcw } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import {
  EXTRA_SLOT_PENDING_NOTICE,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatEventDateTime,
} from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationApplicationDetails({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration, setRevokeReason, setRevokeError, setRevokeModalOpen, setGrantReason,
    setGrantError, setGrantModalOpen, submitting } = c;
  const { extraSlotEffectiveStatus, canRevokeExtraSlot, isPastOrInactiveEvent, isOwnApplication,
    canGrantExtraSlot, promoModeText, hasActiveAllocatedExtraSlot } = d;
  if (!registration) return null;
  return (
    <>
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
    </>
  );
}
