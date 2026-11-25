import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

interface CancelParticipationModalProps { open: boolean; eventTitle: string; busy: boolean; mode: 'pending' | 'registered'; onClose: () => void; onConfirm: () => void; }

export function CancelParticipationModal({ open, eventTitle, busy, mode, onClose, onConfirm }: CancelParticipationModalProps) {
  const title = mode === 'pending' ? 'Withdraw registration application' : 'Cancel registration';
  const cancelLabel = mode === 'pending' ? 'Keep application' : 'Keep ticket';
  const confirmLabel = mode === 'pending' ? 'Confirm withdrawal' : 'Confirm cancellation';
  return (
    <Modal open={open} size="sm" title={title} onClose={() => { if (!busy) onClose(); }} footer={<><Button variant="secondary" onClick={onClose} disabled={busy}>{cancelLabel}</Button><Button variant="destructive-outline" loading={busy} onClick={onConfirm}>{confirmLabel}</Button></>}>
      <p className="ui-m-0 text-text-muted">You are about to change your participation status for <strong className="text-text-strong">{eventTitle}</strong>. You may lose your current position or spot.</p>
    </Modal>
  );
}
