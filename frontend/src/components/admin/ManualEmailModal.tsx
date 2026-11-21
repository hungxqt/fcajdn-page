import { OutboxConfirmDialog } from './workbench/OutboxConfirmDialog';
import { Send } from 'lucide-react';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';
import type { EventStatus, ManualDispatchResponse, ManualEmailType } from '../../types/api';
import { OperationalEmailPanel } from './manual-email/OperationalEmailPanel';
import { PreviewEmailPanel } from './manual-email/PreviewEmailPanel';
import { useManualEmailModal } from './manual-email/useManualEmailModal';

export { MANUAL_EMAIL_CATALOG } from './manual-email/catalog';
export type { ManualEmailTypeSpec } from './manual-email/catalog';

export interface ManualEmailUserSeed {
  id: string;
  name: string;
  email: string;
}

export interface ManualEmailEventSeed {
  id: string;
  title: string;
  status?: EventStatus | string;
}

export interface ManualEmailModalProps {
  open: boolean;
  onClose: () => void;
  onDispatched?: (response: ManualDispatchResponse) => void;
  initialUser?: ManualEmailUserSeed | null;
  initialEvent?: ManualEmailEventSeed | null;
  initialEmailType?: ManualEmailType;
}

function ManualEmailModalInner({
  onClose,
  onDispatched,
  initialUser = null,
  initialEvent = null,
  initialEmailType,
}: Omit<ManualEmailModalProps, 'open'>) {
  const [controller, userPickerInputRef, eventPickerInputRef, testEmailRef] = useManualEmailModal({
    onDispatched,
    initialUser,
    initialEvent,
    initialEmailType,
  });

  const operationalRecipientCount = controller.opScope === 'event_audience'
    ? 'Toàn bộ người đủ điều kiện'
    : 1;
  const operationalFilter = controller.opScope === 'event_audience'
    ? `Sự kiện: ${controller.selectedEvent?.title ?? 'chưa chọn'} · Phạm vi: toàn bộ đối tượng đủ điều kiện`
    : `Người nhận: ${controller.selectedUser?.email ?? 'chưa chọn'}${controller.selectedEvent ? ` · Sự kiện: ${controller.selectedEvent.title}` : ''}`;

  return (
    <>
    <Modal
      open
      size="lg"
      title="Gửi & Kiểm thử email thủ công"
      onClose={onClose}
      footer={
        <>
          <Button type="button" variant="outline" onClick={onClose}>
            Đóng
          </Button>
          {controller.activeMode === 'operational' ? (
            <Button
              type="submit"
              form={`${controller.baseId}-op-form`}
              loading={controller.dispatching}
            >
              <Send size={14} aria-hidden="true" />
              Gửi email thực tế
            </Button>
          ) : null}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div className="tabs" role="tablist" aria-label="Chế độ gửi email thủ công">
          <button
            type="button"
            role="tab"
            aria-selected={controller.activeMode === 'operational'}
            className={`tab-btn ${controller.activeMode === 'operational' ? 'active' : ''}`}
            onClick={() => controller.setActiveMode('operational')}
          >
            Gửi thực tế (Operational)
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={controller.activeMode === 'preview'}
            className={`tab-btn ${controller.activeMode === 'preview' ? 'active' : ''}`}
            onClick={() => controller.setActiveMode('preview')}
          >
            Xem trước &amp; Gửi thử ([THỬ NGHIỆM])
          </button>
        </div>

        {controller.activeMode === 'operational' ? (
          <OperationalEmailPanel
            controller={controller}
            userPickerInputRef={userPickerInputRef}
            eventPickerInputRef={eventPickerInputRef}
          />
        ) : (
          <PreviewEmailPanel controller={controller} testEmailRef={testEmailRef} />
        )}
      </div>
    </Modal>
    <OutboxConfirmDialog
      open={controller.operationalConfirmOpen}
      action="gửi email thực tế"
      recipientCount={operationalRecipientCount}
      activeFilter={operationalFilter}
      recipients={controller.selectedUser ? [`${controller.selectedUser.name} (${controller.selectedUser.email})`] : []}
      preview={<><strong>{controller.opSpec.label}</strong><p className="ui-m-0 ui-mt-2">{controller.opSpec.precondition}</p></>}
      error={controller.dispatchError}
      busy={controller.dispatching}
      finalLabel={controller.opScope === 'event_audience' ? 'Gửi cho toàn bộ đối tượng' : 'Gửi email thực tế'}
      onClose={controller.closeOperationalConfirm}
      onConfirm={() => void controller.confirmOperationalSend()}
    />
    <OutboxConfirmDialog
      open={controller.testConfirmOpen}
      action="gửi email thử nghiệm"
      recipientCount={1}
      activeFilter={`Người nhận thử: ${controller.testToEmail || 'tài khoản quản trị'} · Mẫu: ${controller.previewSpec.label}`}
      recipients={controller.testToEmail ? [controller.testToEmail] : []}
      preview={controller.previewResult?.subject ?? controller.previewSpec.label}
      error={controller.testSendError}
      busy={controller.testSending}
      finalLabel="Gửi email thử nghiệm"
      onClose={() => !controller.testSending && controller.setTestConfirmOpen(false)}
      onConfirm={() => void controller.confirmTestSend()}
    />
    </>
  );
}

export function ManualEmailModal(props: ManualEmailModalProps) {
  if (!props.open) return null;
  const modalKey = `${props.initialUser?.id ?? 'none'}:${props.initialEvent?.id ?? 'none'}:${props.initialEmailType ?? 'auto'}`;
  return (
    <ManualEmailModalInner
      key={modalKey}
      onClose={props.onClose}
      onDispatched={props.onDispatched}
      initialUser={props.initialUser}
      initialEvent={props.initialEvent}
      initialEmailType={props.initialEmailType}
    />
  );
}
