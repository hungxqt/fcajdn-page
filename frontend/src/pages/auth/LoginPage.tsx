import { useState, type FormEvent } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

function sanitizeRedirectTarget(raw: unknown): string {
  if (typeof raw !== 'string') return '/events';
  if (!raw.startsWith('/') || raw.startsWith('//')) return '/events';
  return raw;
}

export function LoginPage() {
  useDocumentTitle('Đăng nhập');
  const { login, deactivatedReason, clearDeactivatedFlag } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const navState = location.state as { from?: string; accountDeactivated?: boolean } | null;
  const redirectTarget = sanitizeRedirectTarget(navState?.from);
  const showDeactivatedBanner = Boolean(navState?.accountDeactivated || deactivatedReason);

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [needsVerification, setNeedsVerification] = useState(false);
  const [resending, setResending] = useState(false);
  const [resendDone, setResendDone] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setNeedsVerification(false);
    setResendDone(false);
    clearDeactivatedFlag?.();

    const localErrs: Record<string, string> = {};
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    if (!password) localErrs.password = 'Vui lòng nhập mật khẩu.';
    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await login(email, password);
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setFieldErrors({});
        setErrorMsg('Tài khoản đã được đóng và không thể đăng nhập lại.');
        return;
      }
      if (err instanceof ApiError && err.code === 'email_not_verified') {
        setNeedsVerification(true);
      }
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleResendVerification = async () => {
    const emailErr = validateEmail(email);
    if (emailErr) {
      setFieldErrors({ email: emailErr });
      return;
    }
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      setResendDone(true);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setResending(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title" style={{ fontSize: 24 }}>
          Đăng nhập
        </h1>
        <p className="page-subtitle">Truy cập tài khoản EventHub của bạn.</p>

        <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
          {showDeactivatedBanner && !errorMsg ? (
            <Alert tone="info">
              {deactivatedReason ||
                'Tài khoản của bạn đã được đóng. Các phiên đăng nhập đã bị thu hồi.'}
            </Alert>
          ) : null}

          {errorMsg ? (
            <Alert
              tone="destructive"
              action={
                needsVerification ? (
                  <Button
                    size="sm"
                    variant="outline"
                    loading={resending}
                    onClick={handleResendVerification}
                  >
                    Gửi lại email
                  </Button>
                ) : undefined
              }
            >
              {errorMsg}
            </Alert>
          ) : null}

          {resendDone ? (
            <Alert tone="success">
              Nếu email tồn tại và chưa được xác nhận, liên kết xác nhận mới đã được gửi vào hộp thư của bạn.
            </Alert>
          ) : null}

          <TextInput
            id="login-email"
            type="email"
            autoComplete="email"
            label="Email"
            required
            placeholder="ban@example.com"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            error={fieldErrors.email}
          />

          <TextInput
            id="login-password"
            type="password"
            autoComplete="current-password"
            label="Mật khẩu"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={fieldErrors.password}
          />

          <div className="flex items-center justify-between text-xs">
            <Link to="/forgot-password" className="text-muted" style={{ textDecoration: 'underline' }}>
              Quên mật khẩu?
            </Link>
            <Link to="/register" className="text-muted" style={{ textDecoration: 'underline' }}>
              Chưa có tài khoản? Đăng ký
            </Link>
          </div>

          <Button type="submit" size="lg" loading={submitting} className="mt-2">
            Đăng nhập
          </Button>
        </form>
      </Card>
    </div>
  );
}
