import { useState, type FormEvent } from 'react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { TextareaField } from '../ui/FormFields';
import {
  countChars,
  REGISTRATION_REASON_MAX,
  REGISTRATION_REASON_MIN,
  validateRegistrationReason,
} from '../../lib/validation';
import { WAITLIST_NOTICE } from '../../lib/format';

export function RegistrationApplicationModal({
  open,
  eventTitle,
  isReapply = false,
  mode = 'apply',
  notice = null,
  submitting,
  formError,
  fieldErrors,
  onClose,
  onSubmit,
}: {
  open: boolean;
  eventTitle: string;
  isReapply?: boolean;
  /** v1.7: `waitlist` submits to API-65 instead of API-17; the typed reason is kept. */
  mode?: 'apply' | 'waitlist';
  notice?: string | null;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onClose: () => void;
  onSubmit: (reason: string) => Promise<void> | void;
}) {
  const [reason, setReason] = useState('');
  const [localError, setLocalError] = useState<string | null>(null);

  if (!open) return null;

  const trimmedLength = countChars(reason.trim());
  const reasonError = localError ?? fieldErrors.reason;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateRegistrationReason(reason);
    if (err) {
      setLocalError(err);
      return;
    }
    setLocalError(null);
    await onSubmit(reason.trim());
  };

  return (
    <Modal
      open={open}
      title={
        mode === 'waitlist'
          ? 'Tham gia danh sách chờ'
          : isReapply
            ? 'Nộp lại đơn đăng ký tham dự'
            : 'Nộp đơn đăng ký tham dự'
      }
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={submitting}>
            Hủy
          </Button>
          <Button type="submit" form="registration-apply-form" loading={submitting}>
            {mode === 'waitlist' ? 'Vào danh sách chờ' : isReapply ? 'Gửi đơn mới' : 'Gửi đơn đăng ký'}
          </Button>
        </>
      }
    >
      <form id="registration-apply-form" className="form-stack" onSubmit={handleSubmit} noValidate>
        <p className="text-muted" style={{ margin: 0 }}>
          Sự kiện: <strong>{eventTitle}</strong>
        </p>

        {notice ? (
          <div role="status" aria-live="polite">
            <Alert tone="warning">{notice}</Alert>
          </div>
        ) : null}

        {mode === 'waitlist' ? (
          <Alert tone="info">
            Sự kiện đã đủ chỗ hoặc đang có người chờ. {WAITLIST_NOTICE}
          </Alert>
        ) : (
          <Alert tone="info">
            Đơn đăng ký sẽ được Ban tổ chức xét duyệt. Việc nộp đơn không tự động giữ chỗ cho đến khi
            đơn được phê duyệt.
            {isReapply
              ? ' Lịch sử các đơn trước đây vẫn được giữ lại và đơn mới cũng cần xét duyệt lại.'
              : ''}
          </Alert>
        )}

        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <TextareaField
          id="registration-reason"
          label="Lý do tham gia sự kiện"
          required
          rows={4}
          placeholder="Chia sẻ ngắn gọn mục tiêu tham dự hoặc kinh nghiệm liên quan của bạn (từ 10 đến 1000 ký tự)..."
          value={reason}
          onChange={(e) => {
            setReason(e.target.value);
            if (localError) setLocalError(null);
          }}
          error={reasonError}
          hint={`${trimmedLength}/${REGISTRATION_REASON_MAX} ký tự (tối thiểu ${REGISTRATION_REASON_MIN} ký tự). Thông tin này chỉ hiển thị cho bạn và Quản trị viên xét duyệt.`}
        />
      </form>
    </Modal>
  );
}
