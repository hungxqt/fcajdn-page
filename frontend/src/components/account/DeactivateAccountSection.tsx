import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { ApiError, deactivateMyAccount } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export function DeactivateAccountSection() {
  const { user, logout } = useAuth();
  const navigate = useNavigate();

  const [modalOpen, setModalOpen] = useState(false);
  const [currentPassword, setCurrentPassword] = useState('');
  const [reason, setReason] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const openModal = () => {
    setErrorMsg(null);
    setFieldErrors({});
    setCurrentPassword('');
    setReason('');
    setModalOpen(true);
  };

  const closeModal = () => {
    if (submitting) return;
    setModalOpen(false);
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const errs: Record<string, string> = {};
    if (!currentPassword) {
      errs.current_password = 'Vui lòng nhập mật khẩu hiện tại để xác nhận đóng tài khoản.';
    }
    if (reason.trim().length > 500) {
      errs.reason = 'Lý do đóng tài khoản tối đa 500 ký tự.';
    }
    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSubmitting(true);
    try {
      await deactivateMyAccount(currentPassword, reason);
      logout();
      navigate('/login', {
        replace: true,
        state: { accountDeactivated: true },
      });
    } catch (err) {
      const mappedFields = extractFieldErrors(err);
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_current_password' || err.code === 'invalid_credentials') &&
        !mappedFields.current_password
      ) {
        mappedFields.current_password = getFriendlyErrorMessage(err);
      }
      setFieldErrors(mappedFields);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <>
      <Card id="deactivate-account" className="danger-zone-card">
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div style={{ maxWidth: 560 }}>
            <h2 className="section-title mb-0">Đóng tài khoản vĩnh viễn</h2>
            <p className="text-sm text-muted mt-2 mb-0">
              Thao tác này không thể hoàn tác. Khi đóng tài khoản:
            </p>
            <ul className="text-sm text-muted mt-2 mb-0" style={{ paddingInlineStart: 18 }}>
              <li>Toàn bộ phiên đăng nhập hiện tại bị thu hồi và bạn không thể đăng nhập lại.</li>
              <li>Các đơn tham dự, danh sách chờ hoặc đề xuất cho sự kiện sắp tới sẽ bị hủy.</li>
              <li>Tài khoản Quản trị viên hoạt động cuối cùng không thể tự đóng.</li>
            </ul>
          </div>
          <Button type="button" variant="destructive-outline" onClick={openModal}>
            Đóng tài khoản
          </Button>
        </div>
      </Card>

      <Modal open={modalOpen} title="Xác nhận đóng tài khoản vĩnh viễn" onClose={closeModal}>
        <form className="form-stack" onSubmit={handleSubmit} noValidate>
          <Alert tone="destructive">
            Sau khi xác nhận, tài khoản <strong>{user.email}</strong> sẽ bị đóng vĩnh viễn và phiên
            làm việc sẽ kết thúc ngay lập tức.
          </Alert>

          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="deactivate-current-password"
            type="password"
            autoComplete="current-password"
            label="Mật khẩu hiện tại"
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={fieldErrors.current_password}
          />

          <TextareaField
            id="deactivate-reason"
            label="Lý do đóng tài khoản (tùy chọn)"
            maxLength={500}
            rows={3}
            placeholder="Ví dụ: Không còn sử dụng địa chỉ email này..."
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            error={fieldErrors.reason}
          />

          <div className="flex items-center justify-end gap-2 flex-wrap mt-2">
            <Button
              type="button"
              variant="secondary"
              autoFocus
              disabled={submitting}
              onClick={closeModal}
            >
              Giữ lại tài khoản
            </Button>
            <Button type="submit" variant="destructive" loading={submitting}>
              Xác nhận đóng tài khoản
            </Button>
          </div>
        </form>
      </Modal>
    </>
  );
}
