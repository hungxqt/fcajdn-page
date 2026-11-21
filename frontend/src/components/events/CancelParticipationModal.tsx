import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

interface CancelParticipationModalProps { open: boolean; eventTitle: string; busy: boolean; mode: 'waitlisted' | 'pending' | 'registered'; onClose: () => void; onConfirm: () => void; }

export function CancelParticipationModal({ open, eventTitle, busy, mode, onClose, onConfirm }: CancelParticipationModalProps) {
  const title = mode === 'waitlisted' ? 'Rời danh sách chờ' : mode === 'pending' ? 'Rút đơn đăng ký tham dự' : 'Hủy đăng ký tham dự';
  const cancelLabel = mode === 'waitlisted' ? 'Ở lại danh sách chờ' : mode === 'pending' ? 'Giữ đơn' : 'Giữ vé';
  const confirmLabel = mode === 'waitlisted' ? 'Xác nhận rời danh sách chờ' : mode === 'pending' ? 'Xác nhận rút đơn' : 'Xác nhận hủy đăng ký';
  return (
    <Modal open={open} title={title} onClose={() => { if (!busy) onClose(); }} footer={<><Button variant="secondary" onClick={onClose} disabled={busy}>{cancelLabel}</Button><Button variant="destructive-outline" loading={busy} onClick={onConfirm}>{confirmLabel}</Button></>}>
      <p className="ui-m-0 text-text-muted">Bạn sắp thay đổi trạng thái tham gia <strong className="text-text-strong">{eventTitle}</strong>. Hành động này có thể làm mất vị trí hoặc chỗ hiện tại.</p>
    </Modal>
  );
}
