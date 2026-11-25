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
    ? 'All eligible recipients'
    : 1;
  const operationalFilter = controller.opScope === 'event_audience'
    ? `Event: ${controller.selectedEvent?.title ?? 'not selected'} · Scope: all eligible audience`
    : `Recipient: ${controller.selectedUser?.email ?? 'not selected'}${controller.selectedEvent ? ` · Event: ${controller.selectedEvent.title}` : ''}`;

  return (
    <>
    <Modal
      open
      size="xl"
      title="Send and test emails manually"
      onClose={onClose}
      footer={
        <>
          <Button type="button" variant="outline" onClick={onClose}>
            Close
          </Button>
          {controller.activeMode === 'operational' ? (
            <Button
              type="submit"
              form={`${controller.baseId}-op-form`}
              loading={controller.dispatching}
            >
              <Send size={14} aria-hidden="true" />
              Send live email
            </Button>
          ) : null}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div className="tabs" role="tablist" aria-label="Manual email mode">
          <button
            type="button"
            role="tab"
            aria-selected={controller.activeMode === 'operational'}
            className={`tab-btn ${controller.activeMode === 'operational' ? 'active' : ''}`}
            onClick={() => controller.setActiveMode('operational')}
          >
            Send live (Operational)
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={controller.activeMode === 'preview'}
            className={`tab-btn ${controller.activeMode === 'preview' ? 'active' : ''}`}
            onClick={() => controller.setActiveMode('preview')}
          >
            Preview &amp; test send ([TEST])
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
      action="send live email"
      recipientCount={operationalRecipientCount}
      activeFilter={operationalFilter}
      recipients={controller.selectedUser ? [`${controller.selectedUser.name} (${controller.selectedUser.email})`] : []}
      preview={<><strong>{controller.opSpec.label}</strong><p className="ui-m-0 ui-mt-2">{controller.opSpec.precondition}</p></>}
      error={controller.dispatchError}
      busy={controller.dispatching}
      finalLabel={controller.opScope === 'event_audience' ? 'Send to entire audience' : 'Send live email'}
      onClose={controller.closeOperationalConfirm}
      onConfirm={() => void controller.confirmOperationalSend()}
    />
    <OutboxConfirmDialog
      open={controller.testConfirmOpen}
      action="send test email"
      recipientCount={1}
      activeFilter={`Test recipient: ${controller.testToEmail || 'admin account'} · Template: ${controller.previewSpec.label}`}
      recipients={controller.testToEmail ? [controller.testToEmail] : []}
      preview={controller.previewResult?.subject ?? controller.previewSpec.label}
      error={controller.testSendError}
      busy={controller.testSending}
      finalLabel="Send test email"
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
