import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { countOwnPending } from '@/lib/offlineCheckInStore';
import { discardOwnPendingCheckIns } from '@/lib/offlineSync';

export interface OfflineDiscardDialogProps {
  open: boolean;
  eventId: string;
  /** Shown in the second confirmation; falls back to "this event". */
  eventTitle?: string | null;
  /** The guard's "Discard and sign out" already was the first confirmation. */
  skipFirstConfirmation?: boolean;
  onClose: () => void;
  onDiscarded: (count: number) => void;
}

function useBrowserOnline(): boolean {
  const [online, setOnline] = useState(() => typeof navigator === 'undefined' || navigator.onLine !== false);
  useEffect(() => {
    const update = () => setOnline(navigator.onLine !== false);
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }, []);
  return online;
}

const OFFLINE_MESSAGE = 'Deleting needs a connection, so the deletion can be recorded. Reconnect and try again.';
const CHANGED_PLACEHOLDER = 'The number of check-ins changed. Check it and confirm again.';

interface Notice {
  tone: 'warning' | 'destructive';
  text: string;
}

/**
 * The owner's deliberate discard of the check-ins one event left unsynced on this device
 * (ADR-multi-account 3.10.5, R7): a first confirmation, then a second one that states the count.
 * The count is read when the second confirmation opens and asked again if it changed; records go
 * only after the audit endpoint answered 204, and any failure deletes nothing. Online only.
 */
export function OfflineDiscardDialog(props: OfflineDiscardDialogProps) {
  if (!props.open) return null;
  return <OfflineDiscardDialogBody key={props.eventId} {...props} />;
}

function OfflineDiscardDialogBody({
  eventId,
  eventTitle,
  skipFirstConfirmation = false,
  onClose,
  onDiscarded,
}: OfflineDiscardDialogProps) {
  const online = useBrowserOnline();
  const [step, setStep] = useState<'first' | 'count'>(skipFirstConfirmation ? 'count' : 'first');
  const [count, setCount] = useState<number | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const onCloseRef = useRef(onClose);
  const messageId = useId();
  const event = eventTitle?.trim() ? eventTitle.trim() : 'this event';
  useLayoutEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  // The count is read when the second confirmation opens.
  useEffect(() => {
    if (step !== 'count') return undefined;
    let active = true;
    void countOwnPending(eventId).then((current) => {
      if (!active) return;
      if (current === 0) onCloseRef.current();
      else setCount(current);
    });
    return () => {
      active = false;
    };
  }, [eventId, step]);

  // The second confirmation reuses this dialog, so the button just pressed would keep the focus
  // and now delete: the focus moves to the safe action.
  useEffect(() => {
    if (step === 'count') cancelRef.current?.focus();
  }, [step]);

  const confirm = async () => {
    if (count === null || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const outcome = await discardOwnPendingCheckIns(eventId, count);
      switch (outcome.kind) {
        case 'discarded':
          onDiscarded(outcome.count);
          return;
        case 'count_changed':
          setCount(outcome.count);
          setNotice({
            tone: 'warning',
            text: `The number of check-ins changed to ${outcome.count}. Check it and confirm again.`,
          });
          return;
        case 'nothing':
          onCloseRef.current();
          return;
        case 'offline':
          setNotice({ tone: 'warning', text: OFFLINE_MESSAGE });
          return;
        case 'failed':
          setNotice({ tone: 'destructive', text: `Nothing was deleted. ${outcome.message}` });
          return;
      }
    } finally {
      setBusy(false);
    }
  };

  const shown: Notice | null = notice ?? (online ? null : { tone: 'warning', text: OFFLINE_MESSAGE });

  if (step === 'first') {
    return (
      <Modal
        open
        size="sm"
        title="Discard check-ins recorded offline?"
        onClose={onClose}
        initialFocusRef={cancelRef}
        footer={
          <>
            <Button ref={cancelRef} type="button" variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button
              type="button"
              variant="destructive"
              disabled={!online}
              aria-describedby={shown ? messageId : undefined}
              onClick={() => {
                setNotice(null);
                setStep('count');
              }}
            >
              Continue
            </Button>
          </>
        }
      >
        <div className="ui-flex ui-flex-col ui-gap-3 text-sm text-text-muted">
          <p className="ui-m-0">
            The check-ins you recorded offline for {event} and never synced will be deleted from this device. You will
            see how many before anything is deleted.
          </p>
          {shown ? (
            <p id={messageId} className="ui-m-0 text-text-strong" role="status">
              {shown.text}
            </p>
          ) : null}
        </div>
      </Modal>
    );
  }

  const noun = count === 1 ? 'check-in' : 'check-ins';
  return (
    <Modal
      open
      size="sm"
      title={count === null ? 'Delete check-ins?' : `Delete ${count} ${noun}?`}
      onClose={() => {
        if (!busy) onClose();
      }}
      initialFocusRef={cancelRef}
      footer={
        <>
          <Button ref={cancelRef} type="button" variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            type="button"
            variant="destructive"
            loading={busy}
            disabled={count === null || !online}
            aria-describedby={shown ? messageId : undefined}
            onClick={() => void confirm()}
          >
            {count === null ? 'Delete' : `Delete ${count} ${noun}`}
          </Button>
        </>
      }
    >
      <div className="ui-flex ui-flex-col ui-gap-3 text-sm text-text-muted">
        <p className="ui-m-0">
          {count === null
            ? 'Counting the check-ins recorded offline…'
            : `Permanently delete ${count} ${noun} recorded offline for ${event}? They were never synced. These attendees will not be marked as checked in, and this cannot be undone.`}
        </p>
        {/* The space stays reserved, so the buttons never move under the pointer; the wrapper stays
            in the accessibility tree, so a revealed message is announced. */}
        <div aria-live="polite">
          <p
            id={messageId}
            className={`ui-m-0 rounded-md border border-solid p-3 ${
              shown?.tone === 'destructive'
                ? 'border-status-error-ring bg-status-error-surface text-status-error-text'
                : 'border-border-hairline bg-surface-muted text-text-strong'
            } ${shown ? '' : 'invisible'}`}
          >
            {shown?.text ?? CHANGED_PLACEHOLDER}
          </p>
        </div>
      </div>
    </Modal>
  );
}
