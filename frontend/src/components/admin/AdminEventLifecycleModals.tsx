import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import type { EventView } from '../../types/api';

export function AdminEventLifecycleModals({
  event,
  busyAction,
  publishOpen,
  cancelOpen,
  cancelReason,
  deleteOpen,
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

      <Modal
        open={deleteOpen}
        title="Delete event draft"
        onClose={() => !busyAction && onCloseDelete()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseDelete} disabled={busyAction}>
              Keep
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmDelete}>
              Delete permanently
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          Are you sure you want to delete the draft <strong>{event.title}</strong>? This cannot be
          undone.
        </p>
      </Modal>
    </>
  );
}
