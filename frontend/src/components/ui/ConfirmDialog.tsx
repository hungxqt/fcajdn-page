import { useRef, type ReactNode } from 'react';
import { Button } from './Button';
import { Modal } from './Modal';

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

/**
 * Accessible confirmation modal built on top of the native `<dialog>` wrapper.
 * Moves initial focus to the safe cancel button when destructive, returns focus to the
 * invoker on close, and closes on Escape without locking document body styles.
 */
export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = 'Confirm',
  cancelLabel = 'Cancel',
  destructive = false,
  busy = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const safeCancelRef = useRef<HTMLButtonElement | null>(null);

  return (
    <Modal
      open={open}
      size="sm"
      title={title}
      onClose={() => {
        if (!busy) onCancel();
      }}
      initialFocusRef={destructive ? safeCancelRef : undefined}
      footer={
        <>
          <Button
            ref={safeCancelRef}
            type="button"
            variant="secondary"
            onClick={onCancel}
            disabled={busy}
          >
            {cancelLabel}
          </Button>
          <Button
            type="button"
            variant={destructive ? 'destructive' : 'primary'}
            loading={busy}
            onClick={onConfirm}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      <div className="text-sm text-text-muted">{description}</div>
    </Modal>
  );
}
