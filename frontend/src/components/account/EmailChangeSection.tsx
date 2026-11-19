import { useState, type FormEvent } from 'react';
import { useAuth } from '../../context/AuthContext';
import { ApiError, cancelEmailChange, requestEmailChange } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateEmail } from '../../lib/validation';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';

export function EmailChangeSection() {
  const { user, setUserDirectly } = useAuth();

  const [newEmail, setNewEmail] = useState('');
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const pending = user.pending_email_change ?? null;

  const handleRequestChange = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);

    const trimmedEmail = newEmail.trim();
    const errs: Record<string, string> = {};
    const emailErr = validateEmail(trimmedEmail);
    if (emailErr) {
      errs.new_email = emailErr;
    } else if (trimmedEmail.toLowerCase() === user.email.toLowerCase()) {
      errs.new_email = 'Email mới phải khác địa chỉ email hiện tại của bạn.';
    }
    if (!currentPassword) {
      errs.current_password = 'Vui lòng nhập mật khẩu hiện tại.';
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSubmitting(true);
    try {
      const res = await requestEmailChange(currentPassword, trimmedEmail);
      setUserDirectly(res.user);
      setNewEmail('');
      setCurrentPassword('');
      setFieldErrors({});
      setSuccessMsg(
        res.message ||
          `Đã gửi liên kết xác nhận đến ${res.user.pending_email_change?.pending_email ?? trimmedEmail}. Vui lòng mở liên kết trong email để hoàn tất đổi địa chỉ email.`,
      );
    } catch (err) {
      const mappedFields = extractFieldErrors(err);
      if (err instanceof ApiError) {
        if (
          (err.code === 'same_as_current' || err.code === 'email_already_exists') &&
          !mappedFields.new_email
        ) {
          mappedFields.new_email = getFriendlyErrorMessage(err);
        }
        if (err.code === 'invalid_current_password' && !mappedFields.current_password) {
          mappedFields.current_password = getFriendlyErrorMessage(err);
        }
      }
      setFieldErrors(mappedFields);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleCancelPending = async () => {
    setErrorMsg(null);
    setSuccessMsg(null);
    setCancelling(true);
    try {
      const updatedUser = await cancelEmailChange();
      setUserDirectly(updatedUser);
      setSuccessMsg('Đã hủy yêu cầu đổi địa chỉ email đang chờ xác nhận.');
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setCancelling(false);
    }
  };

  return (
    <Card id="email-change">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title mb-0">Đổi địa chỉ email</h2>
          <p className="text-sm text-muted mt-1 mb-0">
            Email đăng nhập hiện tại: <strong className="text-primary">{user.email}</strong>
          </p>
        </div>
      </div>

      {pending ? (
        <Alert
          tone="info"
          className="mt-4"
          action={
            <Button
              type="button"
              size="sm"
              variant="outline"
              loading={cancelling}
              disabled={submitting}
              onClick={() => void handleCancelPending()}
            >
              Hủy yêu cầu
            </Button>
          }
        >
          Đang chờ xác nhận đổi sang email <strong>{pending.pending_email}</strong> (hết hạn lúc{' '}
          <span className="tabular-nums">{formatEventDateTime(pending.expires_at)}</span>). Hãy mở
          liên kết trong hộp thư mới và xác nhận khi đang đăng nhập tài khoản này.
        </Alert>
      ) : null}

      <form className="form-stack mt-4" onSubmit={handleRequestChange} noValidate>
        {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
        {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

        <TextInput
          id="email-change-new-email"
          type="email"
          autoComplete="email"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          label="Địa chỉ email mới"
          required
          placeholder="email.moi@example.com"
          hint={
            pending
              ? 'Gửi yêu cầu mới sẽ thay thế yêu cầu đang chờ xác nhận hiện tại.'
              : 'Chúng tôi sẽ gửi liên kết xác nhận đến hộp thư mới trước khi thay đổi có hiệu lực.'
          }
          value={newEmail}
          onChange={(e) => setNewEmail(e.target.value)}
          error={fieldErrors.new_email}
        />

        <TextInput
          id="email-change-current-password"
          type="password"
          autoComplete="current-password"
          label="Mật khẩu hiện tại"
          required
          value={currentPassword}
          onChange={(e) => setCurrentPassword(e.target.value)}
          error={fieldErrors.current_password}
        />

        <div className="flex justify-end">
          <Button type="submit" loading={submitting} disabled={cancelling}>
            Gửi liên kết xác nhận
          </Button>
        </div>
      </form>
    </Card>
  );
}
