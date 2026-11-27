import { useRef } from 'react';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

export function CancelRegistrationModal({
  open,
  eventTitle,
  mode,
  applicationWindowClosed,
  busy,
  onClose,
  onConfirm,
}: {
  open: boolean;
  eventTitle: string;
  mode: 'pending' | 'registered';
  applicationWindowClosed: boolean;
  busy: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const keepButtonRef = useRef<HTMLButtonElement>(null);
  const withdrawing = mode === 'pending';
  const title = withdrawing ? 'Withdraw application' : 'Cancel registration';

  return (
    <Modal
      open={open}
      size="sm"
      title={title}
      initialFocusRef={keepButtonRef}
      onClose={() => { if (!busy) onClose(); }}
      footer={
        <>
          <Button ref={keepButtonRef} variant="secondary" onClick={onClose} disabled={busy}>
            {withdrawing ? 'Keep application' : 'Keep registration'}
          </Button>
          <Button variant="destructive" loading={busy} onClick={onConfirm}>{title}</Button>
        </>
      }
    >
      <div className="ui-flex ui-flex-col ui-gap-2 text-sm text-text-muted wrap-anywhere">
        <p className="ui-m-0 font-semibold text-text-strong">{eventTitle}</p>
        <p className="ui-m-0">
          {withdrawing
            ? 'Withdrawing stops review of your application.'
            : 'Your ticket will be void. Organizers may review pending applications when seats free up.'}
        </p>
        <p className="ui-m-0">
          {applicationWindowClosed
            ? 'The application window is closed.'
            : 'You can apply again while registration is open if you have attempts left.'}
        </p>
      </div>
    </Modal>
  );
}
