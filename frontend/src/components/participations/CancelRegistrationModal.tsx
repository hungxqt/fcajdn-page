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
          ? 'Xác nhận rời danh sách chờ'
          : target?.status === 'pending'
            ? 'Xác nhận rút đơn đăng ký'
            : 'Xác nhận hủy đăng ký'
      }
      onClose={() => !cancelling && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={cancelling}>
            {target?.status === 'waitlisted'
              ? 'Ở lại danh sách chờ'
              : target?.status === 'pending'
                ? 'Giữ đơn'
                : 'Giữ đăng ký'}
          </Button>
          <Button
            variant="destructive"
            loading={cancelling}
            onClick={onConfirm}
          >
            {target?.status === 'waitlisted'
              ? 'Rời danh sách chờ'
              : target?.status === 'pending'
                ? 'Rút đơn'
                : 'Hủy đăng ký'}
          </Button>
        </>
      }
    >
      <p className="text-muted m-0">
        {target?.status === 'waitlisted'
          ? 'Bạn có chắc muốn rời danh sách chờ của sự kiện '
          : target?.status === 'pending'
            ? 'Bạn có chắc muốn rút đơn đăng ký tham dự sự kiện '
            : 'Bạn có chắc muốn hủy đăng ký tham dự sự kiện '}
        <strong>{target?.event.title}</strong>?
      </p>
    </Modal>
  );
}
