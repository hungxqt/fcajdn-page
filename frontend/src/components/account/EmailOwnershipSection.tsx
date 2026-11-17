import { useState, type FormEvent } from 'react';
import { CheckCircle2, MailQuestion } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { requestEmailOwnershipVerification } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { EmailOwnershipPolicyView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';

export interface EmailOwnershipSectionProps {
  policy?: EmailOwnershipPolicyView | null;
  policyLoading?: boolean;
  policyError?: string | null;
  onRetryPolicy?: () => void;
}

function getCombinedPolicySummary(policy: EmailOwnershipPolicyView): string {
  const resetReq = policy.require_email_ownership_for_password_reset;
  const eventReq = policy.require_email_ownership_for_event_emails;

  if (resetReq && eventReq) {
    return 'Hiện tại cả khôi phục mật khẩu qua email và nhận email thông báo sự kiện đều yêu cầu chứng minh sở hữu hộp thư.';
  }
  if (!resetReq && eventReq) {
    return 'Hiện tại email thông báo sự kiện vẫn yêu cầu chứng minh sở hữu hộp thư, trong khi khôi phục mật khẩu qua email không bắt buộc.';
  }
  if (resetReq && !eventReq) {
    return 'Hiện tại khôi phục mật khẩu qua email vẫn yêu cầu chứng minh sở hữu hộp thư, trong khi email thông báo sự kiện không bắt buộc.';
  }
  return 'Hiện tại cả hai tính năng (khôi phục mật khẩu qua email và email thông báo sự kiện) đều không bắt buộc chứng minh sở hữu hộp thư. Bạn vẫn có thể tự nguyện xác minh hộp thư bất cứ lúc nào bên dưới.';
}

export function EmailOwnershipSection({
  policy = null,
  policyLoading = false,
  policyError = null,
  onRetryPolicy,
}: EmailOwnershipSectionProps) {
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
            Chứng minh bạn trực tiếp kiểm soát hộp thư {user.email}. Trạng thái này tách biệt với
            xác minh tài khoản khi đăng nhập.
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

      {policyError && !policy ? (
        <Alert
          tone="warning"
          title="Không tải được chính sách áp dụng"
          className="mt-4"
          action={
            onRetryPolicy ? (
              <Button size="sm" variant="secondary" onClick={onRetryPolicy}>
                Thử lại
              </Button>
            ) : undefined
          }
        >
          {policyError} Hiện không thể xác định liệu khôi phục mật khẩu qua email hay email thông báo
          sự kiện có đang bắt buộc chứng minh sở hữu hộp thư hay không.
        </Alert>
      ) : null}

      {isProven ? (
        <div className="mt-4 flex flex-col gap-2 text-sm text-muted">
          {ownership.verified_at ? (
            <span>Đã xác nhận vào {formatEventDateTime(ownership.verified_at)}.</span>
          ) : (
            <span>Hộp thư đã được xác minh quyền sở hữu.</span>
          )}
          <span className="text-xs text-subtle">
            Bạn đã đáp ứng điều kiện sở hữu hộp thư cho khôi phục mật khẩu qua email và email thông
            báo sự kiện bất kể chính sách hiện tại của quản trị viên.
          </span>
        </div>
      ) : (
        <div className="mt-4 flex flex-col gap-4">
          {policy ? (
            <Alert tone="info">
              <div className="flex flex-col gap-2">
                <div>
                  Tài khoản của bạn đã được kích hoạt để đăng nhập nhưng chưa có bằng chứng kiểm
                  soát hộp thư. Xác minh hộp thư không chặn các thao tác đăng ký sự kiện thông
                  thường.
                </div>
                <ul style={{ margin: 0, paddingLeft: 18 }}>
                  <li>
                    <strong>Khôi phục mật khẩu qua email:</strong>{' '}
                    {policy.require_email_ownership_for_password_reset
                      ? 'Đang bắt buộc — bạn cần chứng minh sở hữu hộp thư trước mới có thể đặt lại mật khẩu qua email.'
                      : 'Hiện không bắt buộc — quản trị viên đang cho phép tài khoản đã xác minh khôi phục mật khẩu qua email dù chưa chứng minh sở hữu hộp thư.'}
                  </li>
                  <li>
                    <strong>Email thông báo sự kiện:</strong>{' '}
                    {policy.require_email_ownership_for_event_emails
                      ? 'Đang bắt buộc — bạn sẽ chưa nhận được email thông báo sự kiện cho đến khi chứng minh sở hữu hộp thư.'
                      : 'Hiện không bắt buộc — tài khoản đã xác minh và bật nhận thông báo vẫn có thể nhận email thông báo sự kiện dù chưa chứng minh sở hữu hộp thư.'}
                  </li>
                </ul>
                <div>{getCombinedPolicySummary(policy)}</div>
              </div>
            </Alert>
          ) : !policyError ? (
            <Alert tone="info">
              {policyLoading
                ? 'Đang kiểm tra chính sách áp dụng cho khôi phục mật khẩu và email thông báo sự kiện...'
                : 'Tài khoản của bạn đã được kích hoạt để đăng nhập nhưng chưa có bằng chứng kiểm soát hộp thư. Bạn vẫn có thể tự nguyện gửi liên kết chứng minh quyền sở hữu hộp thư bên dưới.'}
            </Alert>
          ) : null}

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
