import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';
import type { RegistrationView } from '../../types/api';

export function CancelRegistrationModal({
  target,
  cancelling,
  onClose,
  onConfirm,
}: {
  target: RegistrationView | null;
  cancelling: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  return (
    <Modal
      open={Boolean(target)}
      size="sm"
      title={target?.status === 'pending' ? 'Confirm withdrawal' : 'Confirm cancellation'}
      onClose={() => !cancelling && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={cancelling}>
            {target?.status === 'pending' ? 'Keep application' : 'Keep registration'}
          </Button>
          <Button
            variant="destructive"
            loading={cancelling}
            onClick={onConfirm}
          >
            {target?.status === 'pending' ? 'Withdraw' : 'Cancel registration'}
          </Button>
        </>
      }
    >
      <p className="ui-m-0 ui-text-sm text-text-muted wrap-anywhere">
        {target?.status === 'pending'
          ? 'Are you sure you want to withdraw your registration application for '
          : 'Are you sure you want to cancel your registration for '}
        <strong className="font-semibold text-text-strong">{target?.event.title}</strong>?
      </p>
    </Modal>
  );
}
