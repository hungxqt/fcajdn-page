import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { TextInput } from '../../components/ui/FormFields';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function VerifyEmailPage() {
  useDocumentTitle('Xác nhận email');
  const [searchParams] = useSearchParams();
  const token = searchParams.get('token')?.trim() ?? '';

  const [status, setStatus] = useState<'idle' | 'verifying' | 'verified' | 'error'>(
    token ? 'verifying' : 'idle',
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [resendEmail, setResendEmail] = useState('');
  const [resendError, setResendError] = useState<string | null>(null);
  const [resending, setResending] = useState(false);
  const [resendSent, setResendSent] = useState(false);

  useEffect(() => {
    if (!token) return;
    let active = true;
    (async () => {
      try {
        await apiFetch('/api/v1/auth/verify-email', {
          method: 'POST',
          body: { token },
          skipAuthRedirect: true,
        });
        if (active) setStatus('verified');
      } catch (err) {
        if (active) {
          setStatus('error');
          setErrorMsg(getFriendlyErrorMessage(err));
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [token]);

  const handleResend = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateEmail(resendEmail);
    if (err) {
      setResendError(err);
      return;
    }
    setResendError(null);
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: resendEmail.trim() },
        skipAuthRedirect: true,
      });
      setResendSent(true);
    } catch (apiErr) {
      setResendError(getFriendlyErrorMessage(apiErr));
    } finally {
      setResending(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title" style={{ fontSize: 24 }}>
          Xác nhận email
        </h1>

        {status === 'verifying' ? (
          <Alert tone="info" className="mt-4">
            Đang xác nhận liên kết kích hoạt tài khoản...
          </Alert>
        ) : null}

        {status === 'verified' ? (
          <>
            <Alert tone="success" className="mt-4">
              Email của bạn đã được xác nhận thành công. Bây giờ bạn có thể đăng nhập.
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                Đăng nhập ngay
              </Link>
            </div>
          </>
        ) : null}

        {status === 'error' && errorMsg ? (
          <Alert tone="destructive" className="mt-4">
            {errorMsg}
          </Alert>
        ) : null}

        {status !== 'verified' && status !== 'verifying' ? (
          <form className="form-stack mt-6" onSubmit={handleResend} noValidate>
            <p className="text-sm text-muted" style={{ margin: 0 }}>
              Chưa nhận được email hoặc liên kết đã hết hạn? Nhập email đăng ký để nhận liên kết mới.
            </p>
            {resendSent ? (
              <Alert tone="success">
                Nếu email tồn tại và chưa xác nhận, một liên kết mới vừa được gửi đi.
              </Alert>
            ) : null}
            <TextInput
              id="resend-email"
              type="email"
              label="Email"
              required
              value={resendEmail}
              onChange={(e) => setResendEmail(e.target.value)}
              error={resendError ?? undefined}
            />
            <Button type="submit" loading={resending}>
              Gửi lại email xác nhận
            </Button>
          </form>
        ) : null}
      </Card>
    </div>
  );
}
