import { Mic, Ticket } from 'lucide-react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Card } from '../ui/Card';

export function ParticipationModal({ open, eventTitle, canAttend, canSpeak, registering, onClose, onRegisterAttendee, onGoApplySpeaker }: {
  open: boolean; eventTitle: string; canAttend: boolean; canSpeak: boolean; registering: boolean;
  onClose: () => void; onRegisterAttendee: () => void; onGoApplySpeaker: () => void;
}) {
  return (
    <Modal open={open} title="Chọn vai trò tham gia" onClose={() => !registering && onClose()} footer={<Button variant="secondary" onClick={onClose} disabled={registering}>Đóng</Button>}>
      <div className="flex flex-col gap-4">
        <p className="m-0 text-text-muted">Sự kiện <strong className="text-text-strong">{eventTitle}</strong> chỉ cho phép một vai trò trên mỗi tài khoản.</p>
        <Alert tone="info">Nếu muốn trở thành diễn giả, hãy nộp đề xuất trước.</Alert>
        {canAttend ? <Card compact className="flex flex-wrap items-center justify-between gap-4"><div className="min-w-0"><p className="m-0 inline-flex items-center gap-2 font-semibold"><Ticket className="size-ext-16" aria-hidden="true" />Người tham dự</p><p className="mt-2 mb-0 text-sm text-text-muted">Gửi lý do tham gia để ban tổ chức xét duyệt.</p></div><Button onClick={onRegisterAttendee} loading={registering}>Đăng ký</Button></Card> : null}
        {canSpeak ? <Card compact className="flex flex-wrap items-center justify-between gap-4"><div className="min-w-0"><p className="m-0 inline-flex items-center gap-2 font-semibold"><Mic className="size-ext-16" aria-hidden="true" />Diễn giả</p><p className="mt-2 mb-0 text-sm text-text-muted">Gửi nội dung bài nói qua biểu mẫu ba bước.</p></div><Button variant="outline" onClick={onGoApplySpeaker} disabled={registering}>Nộp bài Speaker</Button></Card> : null}
      </div>
    </Modal>
  );
}
