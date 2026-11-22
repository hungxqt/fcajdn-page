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
      title={
        target?.status === 'waitlisted'
          ? 'Confirm leaving waitlist'
          : target?.status === 'pending'
            ? 'Confirm withdrawal'
            : 'Confirm cancellation'
      }
      onClose={() => !cancelling && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={cancelling}>
            {target?.status === 'waitlisted'
              ? 'Stay on waitlist'
              : target?.status === 'pending'
                ? 'Keep application'
                : 'Keep registration'}
          </Button>
          <Button
            variant="destructive"
            loading={cancelling}
            onClick={onConfirm}
          >
            {target?.status === 'waitlisted'
              ? 'Leave waitlist'
              : target?.status === 'pending'
                ? 'Withdraw'
                : 'Cancel registration'}
          </Button>
        </>
      }
    >
      <p className="text-muted m-0">
        {target?.status === 'waitlisted'
          ? 'Are you sure you want to leave the waitlist for '
          : target?.status === 'pending'
            ? 'Are you sure you want to withdraw your registration application for '
            : 'Are you sure you want to cancel your registration for '}
        <strong>{target?.event.title}</strong>?
      </p>
    </Modal>
  );
}
