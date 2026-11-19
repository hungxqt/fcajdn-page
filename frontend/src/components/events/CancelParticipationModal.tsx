import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

interface CancelParticipationModalProps {
  open: boolean;
  eventTitle: string;
  busy: boolean;
  mode: 'waitlisted' | 'pending' | 'registered';
  onClose: () => void;
  onConfirm: () => void;
}

/** Confirmation modal for leaving the waitlist, withdrawing a pending application, or cancelling a ticket. */
export function CancelParticipationModal({
  open,
  eventTitle,
  busy,
  mode,
  onClose,
  onConfirm,
}: CancelParticipationModalProps) {
  const isWaitlisted = mode === 'waitlisted';
  const isPending = mode === 'pending';

  return (
    <Modal
      open={open}
      title={
        isWaitlisted
          ? 'Rời danh sách chờ'
          : isPending
            ? 'Rút đơn đăng ký tham dự'
            : 'Hủy đăng ký tham dự'
      }
      onClose={() => {
        if (!busy) onClose();
      }}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            {isWaitlisted ? 'Ở lại danh sách chờ' : isPending ? 'Giữ đơn' : 'Giữ vé'}
          </Button>
          <Button variant="destructive" loading={busy} onClick={onConfirm}>
            {isWaitlisted
              ? 'Xác nhận rời danh sách chờ'
              : isPending
                ? 'Xác nhận rút đơn'
                : 'Xác nhận hủy đăng ký'}
          </Button>
        </>
      }
    >
      <p className="text-muted m-0">
        {isWaitlisted ? (
          <>
            Bạn sẽ rời danh sách chờ của <strong>{eventTitle}</strong>. Nếu tham gia lại, bạn sẽ đứng
            cuối danh sách.
          </>
        ) : isPending ? (
          <>
            Sau khi rút đơn đăng ký tham dự <strong>{eventTitle}</strong>, bạn có thể nộp đơn lại
            hoặc gửi đề xuất làm diễn giả nếu cổng vẫn đang mở.
          </>
        ) : (
          <>
            Sau khi hủy đăng ký tham dự <strong>{eventTitle}</strong>, chỗ ngồi của bạn sẽ được giải
            phóng và bạn có thể nộp đơn đăng ký lại (cần duyệt lại) hoặc gửi đề xuất làm diễn giả
            nếu cổng còn mở.
          </>
        )}
      </p>
    </Modal>
  );
}
