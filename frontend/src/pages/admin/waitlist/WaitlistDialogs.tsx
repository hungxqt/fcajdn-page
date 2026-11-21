import { OutboxConfirmDialog } from '../../../components/admin/workbench/OutboxConfirmDialog';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE, PROMOTION_NOTICE } from '../../../lib/format';
import type { WaitlistController } from './useWaitlistPage';

export function WaitlistDialogs({ controller: c }: { controller: WaitlistController; }) {
  const {
    dialog,
    setDialog,
    setDialogError,
    busyId,
    submitDialog,
    dialogText,
    setDialogText,
    dialogError,
    overCapacityPrompt,
    setOverCapacityPrompt,
    executePromoteNext,
    grantTargets,
    setGrantTargets,
    grantSubmitting,
    handleGrantSubmit,
    grantFormError,
    grantReason,
    setGrantReason,
    grantFieldErrors,
    setGrantFieldErrors,
    batchNeedsFifoOverride,
    eventId,
    lifecycle,
    sourceType,
    applicantStatus,
    searchDraft,
    sort,
    grantFifoReason,
    setGrantFifoReason,
  } = c;
  const activeFilterSummary = [
    eventId ? `Sự kiện: ${grantTargets?.[0]?.event_title ?? eventId}` : 'Mọi sự kiện',
    `Vòng đời: ${lifecycle}`,
    sourceType ? `Nguồn: ${sourceType}` : 'Mọi nguồn',
    applicantStatus ? `Tài khoản: ${applicantStatus}` : 'Mọi tài khoản',
    searchDraft.trim() ? `Tìm kiếm: ${searchDraft.trim()}` : null,
    `Sắp xếp: ${sort}`,
  ].filter(Boolean).join(' · ');
  return (
    <>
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

      <OutboxConfirmDialog
        open={grantTargets !== null}
        action="cấp suất bổ sung đích danh"
        recipientCount={grantTargets?.length ?? 0}
        activeFilter={activeFilterSummary}
        recipients={(grantTargets ?? []).map((target) => target.user.name)}
        preview={EXTRA_SLOT_PENDING_NOTICE}
        error={grantFormError}
        busy={grantSubmitting}
        finalLabel="Xác nhận cấp suất bổ sung"
        confirmForm="grant-extra-slots-form"
        onClose={() => !grantSubmitting && setGrantTargets(null)}
      >
        <form
          id="grant-extra-slots-form"
          className="form-stack"
          onSubmit={handleGrantSubmit}
          noValidate
        >
          {grantFormError ? <Alert tone="destructive">{grantFormError}</Alert> : null}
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
      </OutboxConfirmDialog>
    </>
  );
}
