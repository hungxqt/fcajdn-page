import { useRef, type RefObject } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';
import type { EventStatus } from '../../types/api';

export type RemovableEvent = {
  id: string;
  title: string;
  status: EventStatus;
  registered_count?: number | null;
  approved_speaker_count?: number | null;
  pending_application_count?: number | null;
};

export function RemoveEventModal({
  open,
  event,
  busy,
  error,
  staleNotice,
  confirmDisabled = false,
  fallbackFocusRef,
  onClose,
  onConfirm,
}: {
  open: boolean;
  event: RemovableEvent | null;
  busy: boolean;
  error?: string | null;
  staleNotice?: string | null;
  confirmDisabled?: boolean;
  fallbackFocusRef?: RefObject<HTMLElement | null>;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const keepBtnRef = useRef<HTMLButtonElement | null>(null);

  if (!event) {
    return null;
  }

  const impactItems: string[] = [];
  if ((event.registered_count ?? 0) > 0) {
    const count = event.registered_count ?? 0;
    impactItems.push(`${count} confirmed ${count === 1 ? 'attendee' : 'attendees'}`);
  }
  if ((event.pending_application_count ?? 0) > 0) {
    const count = event.pending_application_count ?? 0;
    impactItems.push(`${count} pending ${count === 1 ? 'application' : 'applications'}`);
  }
  if ((event.approved_speaker_count ?? 0) > 0) {
    const count = event.approved_speaker_count ?? 0;
    impactItems.push(`${count} approved ${count === 1 ? 'speaker' : 'speakers'}`);
  }

  return (
    <Modal
      open={open}
      size="sm"
      title="Remove event"
      onClose={() => !busy && onClose()}
      initialFocusRef={keepBtnRef}
      fallbackFocusRef={fallbackFocusRef}
      footer={
        <>
          <Button
            ref={keepBtnRef}
            variant="secondary"
            onClick={onClose}
            disabled={busy}
          >
            Keep event
          </Button>
          <Button variant="destructive" loading={busy} disabled={busy || confirmDisabled} onClick={onConfirm}>
            Remove permanently
          </Button>
        </>
      }
    >
      <div className="ui-flex-col ui-gap-3">
        {staleNotice ? <Alert tone="warning">{staleNotice}</Alert> : null}
        {error ? <Alert tone="destructive">{error}</Alert> : null}

        <p className="text-text-muted m-0">
          Are you sure you want to permanently remove <strong className="text-text-strong">{event.title}</strong>?
        </p>

        <p className="text-text-muted m-0">
          {event.status === 'draft'
            ? 'This draft and any uploaded banner will be permanently deleted and removed from all event lists. This action cannot be undone.'
            : 'This event will be permanently deleted and removed from all event lists, along with its registrations, speaker proposals, uploaded files, tickets, check-ins, and feedback. This action cannot be undone.'}
        </p>

        {event.status === 'published' ? (
          <p className="text-text-subtle m-0 text-xs">
            Unlike canceling an event, removing an event does not send cancellation emails to attendees.
          </p>
        ) : null}

        {impactItems.length > 0 ? (
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3 text-sm text-text-default tabular-nums">
            <div className="text-xs font-medium uppercase tracking-wider text-text-subtle pb-1">
              Records that will be deleted
            </div>
            <div>{impactItems.join(' · ')}</div>
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
