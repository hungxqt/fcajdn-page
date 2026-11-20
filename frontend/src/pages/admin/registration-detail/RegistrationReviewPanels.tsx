import { CheckCircle2, XCircle } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, registrationStatusLabel } from '../../../lib/format';
import { REVIEW_NOTE_MAX } from '../../../lib/validation';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationReviewPanels({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const {
    registration,
    approveNote,
    setApproveNote,
    approveNoteError,
    setApproveNoteError,
    submitting,
    priorityModalOpen,
    handleApprove,
    openPriorityModal,
    rejectNote,
    setRejectNote,
    rejectNoteError,
    setRejectNoteError,
    handleReject,
  } = c;
  const { effectiveStatus, confirmedSourceText, approveCharCount, rejectCharCount, isPastOrInactiveEvent,
    canReviewPendingPublished, blockedLabel, canApproveWithPriorityOverride, hasActiveAllocatedExtraSlot } = d;
  if (!registration) return null;
  return (
    <>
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
    </>
  );
}
