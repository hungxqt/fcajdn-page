import { useState, type FormEvent } from 'react';
import { CheckCircle2, MailQuestion } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { requestEmailOwnershipVerification } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';

export function EmailOwnershipSection() {
  const { user } = useAuth();
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const ownership = user.email_ownership ?? { status: 'unproven' as const, verified_at: null };
  const isProven = ownership.status === 'proven';

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSuccessMsg(null);
    setErrorMsg(null);

    if (!currentPassword) {
      setFieldErrors({ current_password: 'Vui lòng nhập mật khẩu hiện tại.' });
      return;
    }

    setFieldErrors({});
    setSubmitting(true);
    try {
      const res = await requestEmailOwnershipVerification(currentPassword);
      setCurrentPassword('');
      setSuccessMsg(
        res.message ||
          'Nếu yêu cầu hợp lệ, hướng dẫn xác minh quyền sở hữu hộp thư sẽ được gửi tới email đã đăng ký.',
      );
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Card id="email-ownership">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title" style={{ marginBottom: 4 }}>
            Quyền sở hữu hộp thư
          </h2>
          <p className="text-sm text-subtle" style={{ margin: 0 }}>
            Chứng minh bạn trực tiếp kiểm soát hộp thư {user.email} để nhận thông báo sự kiện và
            dùng tính năng khôi phục mật khẩu.
          </p>
        </div>

        <Badge tone={isProven ? 'ink' : 'neutral'}>
          {isProven ? (
            <>
              <CheckCircle2 size={13} aria-hidden="true" />
              <span>Đã chứng minh sở hữu hộp thư</span>
            </>
          ) : (
            <>
              <MailQuestion size={13} aria-hidden="true" />
              <span>Chưa chứng minh sở hữu hộp thư</span>
            </>
          )}
        </Badge>
      </div>

      {isProven ? (
        <div className="mt-4 text-sm text-muted">
          {ownership.verified_at ? (
            <span>Đã xác nhận vào {formatEventDateTime(ownership.verified_at)}.</span>
          ) : (
            <span>Hộp thư đã được xác minh quyền sở hữu.</span>
          )}
        </div>
      ) : (
        <div className="mt-4 flex flex-col gap-4">
          <Alert tone="info">
            Tài khoản của bạn đã được kích hoạt để đăng nhập nhưng chưa có bằng chứng kiểm soát hộp
            thư. Xác minh hộp thư là tùy chọn không chặn các thao tác đăng ký sự kiện thông thường,
            nhưng cần thiết nếu bạn muốn đặt lại mật khẩu qua email hoặc nhận email thông báo sự
            kiện.
          </Alert>

          <form className="form-stack" onSubmit={handleSubmit} noValidate>
            {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            <TextInput
              id="ownership-current-password"
              type="password"
              autoComplete="current-password"
              label="Mật khẩu hiện tại để xác thực yêu cầu"
              required
              value={currentPassword}
              onChange={(e) => setCurrentPassword(e.target.value)}
              error={fieldErrors.current_password}
              hint="Liên kết xác nhận sẽ được gửi về địa chỉ email hiện tại của tài khoản."
            />

            <div className="flex justify-end">
              <Button type="submit" loading={submitting}>
                Gửi liên kết xác minh hộp thư
              </Button>
            </div>
          </form>
        </div>
      )}
    </Card>
  );
}
