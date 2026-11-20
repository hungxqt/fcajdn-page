import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE } from '../../../lib/format';
import { REVIEW_NOTE_MAX } from '../../../lib/validation';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueDialogs({ model }: { model: AdminRegistrationsQueueModel }) {
  const { priorityModal, setPriorityModal, overrideReason, setOverrideReason, overrideReviewNote,
    setOverrideReviewNote, overrideFieldErrors, setOverrideFieldErrors, overrideFormError,
    overrideSubmitting, grantTarget, setGrantTarget, grantReason, setGrantReason, grantError,
    setGrantError, grantSubmitting, handlePriorityOverrideSubmit, handleGrantExtraSubmit } = model;
  return (
<>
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
</>
  );
}
