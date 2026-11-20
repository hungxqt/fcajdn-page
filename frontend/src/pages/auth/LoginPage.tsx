import { useEffect, useRef, useState, type FormEvent } from 'react';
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
  const { login, completeMfaLogin, deactivatedReason, clearDeactivatedFlag } = useAuth();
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

  const [mfaChallenge, setMfaChallenge] = useState<{ token: string } | null>(null);
  const [factorMode, setFactorMode] = useState<'totp' | 'recovery'>('totp');
  const [mfaCode, setMfaCode] = useState('');
  const mfaHeadingRef = useRef<HTMLHeadingElement | null>(null);

  useEffect(() => {
    if (mfaChallenge) {
      mfaHeadingRef.current?.focus();
    }
  }, [mfaChallenge]);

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
      const outcome = await login(email, password);
      if (outcome.status === 'mfa_required') {
        setPassword('');
        setFactorMode('totp');
        setMfaCode('');
        setFieldErrors({});
        setErrorMsg(null);
        setMfaChallenge({ token: outcome.mfaChallengeToken });
        return;
      }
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

  const handleMfaSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!mfaChallenge) return;
    setErrorMsg(null);

    const trimmed = mfaCode.trim();
    const localErrs: Record<string, string> = {};
    if (factorMode === 'totp') {
      if (!/^\d{6}$/.test(trimmed)) {
        localErrs.code = 'Mã xác thực phải gồm đúng 6 chữ số.';
      }
    } else if (!trimmed) {
      localErrs.recovery_code = 'Vui lòng nhập mã khôi phục.';
    }
    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await completeMfaLogin({
        mfaChallengeToken: mfaChallenge.token,
        code: factorMode === 'totp' ? trimmed : undefined,
        recoveryCode: factorMode === 'recovery' ? trimmed : undefined,
      });
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setMfaChallenge(null);
        setMfaCode('');
        setFieldErrors({});
        setErrorMsg('Tài khoản đã được đóng và không thể đăng nhập lại.');
        return;
      }
      if (err instanceof ApiError && err.code === 'invalid_mfa_code') {
        setMfaCode('');
        setFieldErrors(extractFieldErrors(err));
        setErrorMsg(getFriendlyErrorMessage(err));
        return;
      }
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_token' || err.code === 'invalid_credentials')
      ) {
        setMfaChallenge(null);
        setMfaCode('');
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

        {mfaChallenge ? (
          <form className="form-stack mt-6" onSubmit={handleMfaSubmit} noValidate>
            <h2
              ref={mfaHeadingRef}
              tabIndex={-1}
              className="section-title m-0 mfa-focus-heading"
            >
              Xác thực hai yếu tố (2FA)
            </h2>
            <p className="text-sm text-muted m-0">
              Tài khoản <strong>{email.trim()}</strong> yêu cầu yếu tố xác thực thứ hai để hoàn tất
              đăng nhập.
            </p>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            {factorMode === 'totp' ? (
              <div className="field">
                <label className="field-label" htmlFor="login-mfa-code">
                  Mã xác thực 6 chữ số <span aria-hidden="true">*</span>
                </label>
                <p id="login-mfa-code-hint" className="field-hint mt-0 mb-1">
                  Nhập mã 6 chữ số từ ứng dụng xác thực của bạn.
                </p>
                <input
                  id="login-mfa-code"
                  type="text"
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  pattern="[0-9]{6}"
                  maxLength={6}
                  required
                  placeholder="123456"
                  value={mfaCode}
                  onChange={(e) => {
                    setMfaCode(e.target.value);
                    if (fieldErrors.code) {
                      setFieldErrors((prev) => ({ ...prev, code: '' }));
                    }
                  }}
                  aria-invalid={Boolean(fieldErrors.code) || undefined}
                  aria-describedby={
                    fieldErrors.code
                      ? 'login-mfa-code-hint login-mfa-code-error'
                      : 'login-mfa-code-hint'
                  }
                  className={`input ${fieldErrors.code ? 'input-error' : ''}`.trim()}
                />
                {fieldErrors.code ? (
                  <span id="login-mfa-code-error" className="field-error" role="alert">
                    {fieldErrors.code}
                  </span>
                ) : null}
              </div>
            ) : (
              <TextInput
                id="login-mfa-recovery-code"
                type="text"
                autoComplete="off"
                spellCheck={false}
                label="Mã khôi phục một lần"
                required
                placeholder="XXXXX-XXXXX"
                value={mfaCode}
                onChange={(e) => {
                  setMfaCode(e.target.value);
                  if (fieldErrors.recovery_code) {
                    setFieldErrors((prev) => ({ ...prev, recovery_code: '' }));
                  }
                }}
                error={fieldErrors.recovery_code}
              />
            )}

            <Button type="submit" size="lg" loading={submitting} className="mt-2">
              Xác minh và đăng nhập
            </Button>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={submitting}
                onClick={() => {
                  setFactorMode((prev) => (prev === 'totp' ? 'recovery' : 'totp'));
                  setMfaCode('');
                  setFieldErrors({});
                  setErrorMsg(null);
                }}
              >
                {factorMode === 'totp' ? 'Dùng mã khôi phục thay thế' : 'Dùng mã 6 chữ số'}
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={submitting}
                onClick={() => {
                  setMfaChallenge(null);
                  setMfaCode('');
                  setFieldErrors({});
                  setErrorMsg(null);
                }}
              >
                Quay lại đăng nhập
              </Button>
            </div>
          </form>
        ) : (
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
            spellCheck={false}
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
        )}
      </Card>
    </div>
  );
}
