import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE } from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function RegistrationDetailDialogs({ controller: c }: { controller: RegistrationDetailController; }) {
  const { registration, priorityModalOpen, submitting, setPriorityModalOpen, handlePriorityOverrideSubmit,
    overrideModalError, overrideRankHint, overrideReason, setOverrideReason, overrideReasonError, setOverrideReasonError,
    grantModalOpen, grantSubmitting, setGrantModalOpen, handleGrantExtraSubmit, grantReason,
    setGrantReason, grantError, setGrantError, revokeModalOpen, revokeSubmitting, setRevokeModalOpen,
    handleRevokeExtraSubmit, revokeReason, setRevokeReason, revokeError, setRevokeError } = c;
  if (!registration) return null;
  return (
    <>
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
    </>
  );
}
