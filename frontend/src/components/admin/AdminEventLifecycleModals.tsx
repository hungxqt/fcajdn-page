import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { RemoveEventModal } from './RemoveEventModal';
import type { EventView } from '../../types/api';

export function AdminEventLifecycleModals({
  event,
  busyAction,
  publishOpen,
  cancelOpen,
  cancelReason,
  deleteOpen,
  deleteError,
  onClosePublish,
  onConfirmPublish,
  onCloseCancel,
  onCancelReasonChange,
  onConfirmCancel,
  onCloseDelete,
  onConfirmDelete,
}: {
  event: EventView;
  busyAction: boolean;
  publishOpen: boolean;
  cancelOpen: boolean;
  cancelReason: string;
  deleteOpen: boolean;
  deleteError?: string | null;
  onClosePublish: () => void;
  onConfirmPublish: () => void;
  onCloseCancel: () => void;
  onCancelReasonChange: (val: string) => void;
  onConfirmCancel: () => void;
  onCloseDelete: () => void;
  onConfirmDelete: () => void;
}) {
  return (
    <>
      <Modal
        open={publishOpen}
        title="Publish event"
        onClose={() => !busyAction && onClosePublish()}
        footer={
          <>
            <Button variant="secondary" onClick={onClosePublish} disabled={busyAction}>
              Cancel
            </Button>
            <Button loading={busyAction} onClick={onConfirmPublish}>
              Confirm publish
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          After you publish <strong>{event.title}</strong>, the event becomes public and the system
          sends notification emails to users who subscribed for updates.
        </p>
      </Modal>

      <Modal
        open={cancelOpen}
        title="Cancel event"
        onClose={() => !busyAction && onCloseCancel()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseCancel} disabled={busyAction}>
              Back
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmCancel}>
              Confirm cancellation
            </Button>
          </>
        }
      >
        <TextareaField
          id="cancel-event-reason"
          label="Cancellation reason"
          required
          placeholder="Enter a reason to show to attendees and speakers..."
          value={cancelReason}
          onChange={(e) => onCancelReasonChange(e.target.value)}
        />
      </Modal>

      <RemoveEventModal
        open={deleteOpen}
        event={event}
        busy={busyAction}
        error={deleteError}
        onClose={onCloseDelete}
        onConfirm={onConfirmDelete}
      />
    </>
  );
}
