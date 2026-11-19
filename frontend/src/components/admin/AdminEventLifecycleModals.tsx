import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import type { EventView } from '../../types/api';

export function AdminEventLifecycleModals({
  event,
  busyAction,
  publishOpen,
  cancelOpen,
  cancelReason,
  deleteOpen,
  onClosePublish,
  onConfirmPublish,
  onCloseCancel,
  onCancelReasonChange,
  onConfirmCancel,
  onCloseDelete,
  onConfirmDelete,
}: {
  event: EventView;
  busyAction: boolean;
  publishOpen: boolean;
  cancelOpen: boolean;
  cancelReason: string;
  deleteOpen: boolean;
  onClosePublish: () => void;
  onConfirmPublish: () => void;
  onCloseCancel: () => void;
  onCancelReasonChange: (val: string) => void;
  onConfirmCancel: () => void;
  onCloseDelete: () => void;
  onConfirmDelete: () => void;
}) {
  return (
    <>
      <Modal
        open={publishOpen}
        title="Công bố sự kiện"
        onClose={() => !busyAction && onClosePublish()}
        footer={
          <>
            <Button variant="secondary" onClick={onClosePublish} disabled={busyAction}>
              Hủy
            </Button>
            <Button loading={busyAction} onClick={onConfirmPublish}>
              Xác nhận công bố
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          Sau khi công bố <strong>{event.title}</strong>, sự kiện sẽ hiển thị công khai và hệ thống
          sẽ gửi email thông báo tới người dùng đã đăng ký nhận tin.
        </p>
      </Modal>

      <Modal
        open={cancelOpen}
        title="Hủy sự kiện"
        onClose={() => !busyAction && onCloseCancel()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseCancel} disabled={busyAction}>
              Quay lại
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmCancel}>
              Xác nhận hủy sự kiện
            </Button>
          </>
        }
      >
        <TextareaField
          id="cancel-event-reason"
          label="Lý do hủy sự kiện"
          required
          placeholder="Nhập lý do hiển thị cho người tham dự và diễn giả..."
          value={cancelReason}
          onChange={(e) => onCancelReasonChange(e.target.value)}
        />
      </Modal>

      <Modal
        open={deleteOpen}
        title="Xóa bản nháp sự kiện"
        onClose={() => !busyAction && onCloseDelete()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseDelete} disabled={busyAction}>
              Giữ lại
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmDelete}>
              Xóa vĩnh viễn
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          Bạn có chắc chắn muốn xóa bản nháp <strong>{event.title}</strong>? Thao tác này không thể
          hoàn tác.
        </p>
      </Modal>
    </>
  );
}
