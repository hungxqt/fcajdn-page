import { Mic, Ticket } from 'lucide-react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';

export function ParticipationModal({
  open,
  eventTitle,
  canAttend,
  canSpeak,
  registering,
  onClose,
  onRegisterAttendee,
  onGoApplySpeaker,
}: {
  open: boolean;
  eventTitle: string;
  canAttend: boolean;
  canSpeak: boolean;
  registering: boolean;
  onClose: () => void;
  onRegisterAttendee: () => void;
  onGoApplySpeaker: () => void;
}) {
  return (
    <Modal
      open={open}
      title="Chọn vai trò tham gia"
      onClose={() => !registering && onClose()}
      footer={
        <Button variant="secondary" onClick={onClose} disabled={registering}>
          Đóng
        </Button>
      }
    >
      <p className="text-muted" style={{ marginTop: 0 }}>
        Sự kiện <strong>{eventTitle}</strong> hiện mở cả hai hình thức tham gia. Bạn chỉ có thể chọn một vai trò cho mỗi sự kiện.
      </p>

      <Alert tone="info" className="mb-4">
        Nếu bạn muốn trở thành diễn giả, hãy chọn nộp đề xuất diễn giả trước — bạn không cần đăng ký vé tham dự.
      </Alert>

      <div className="flex flex-col gap-3">
        {canAttend ? (
          <div className="card card-compact flex items-center justify-between gap-3">
            <div>
              <div className="font-semibold flex items-center gap-2">
                <Ticket size={16} aria-hidden="true" />
                Người tham dự (cần xét duyệt)
              </div>
              <div className="text-xs text-subtle mt-1">
                Gửi đơn kèm lý do tham gia để ban tổ chức xét duyệt. Suất chỉ được giữ sau khi được duyệt.
              </div>
            </div>
            <Button onClick={onRegisterAttendee} loading={registering}>
              Nộp đơn tham dự
            </Button>
          </div>
        ) : null}

        {canSpeak ? (
          <div className="card card-compact flex items-center justify-between gap-3">
            <div>
              <div className="font-semibold flex items-center gap-2">
                <Mic size={16} aria-hidden="true" />
                Diễn giả
              </div>
              <div className="text-xs text-subtle mt-1">
                Gửi đề xuất chủ đề chia sẻ để ban tổ chức xét duyệt vào chương trình.
              </div>
            </div>
            <Button variant="outline" onClick={onGoApplySpeaker} disabled={registering}>
              Gửi đề xuất
            </Button>
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
