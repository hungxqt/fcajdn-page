import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors } from '../../lib/errors';
import { guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import { removeQueryParamFromAddressBar } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validatePassword } from '../../lib/validation';

export function ResetPasswordPage() {
  useDocumentTitle('Reset password');
  const [searchParams] = useSearchParams();
  // Read once: the token is removed from the address bar right after (BUG-12).
  const [tokenFromUrl] = useState(() => searchParams.get('token')?.trim() ?? '');

  const [token, setToken] = useState(tokenFromUrl);
  const [password, setPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorBanner, setErrorBanner] = useState<{
    tone: 'warning' | 'destructive';
    message: string;
  } | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [done, setDone] = useState(false);

  const submitGuardRef = useRef(false);
  const mountedRef = useRef(true);
  const cooldown = useRateLimitCooldown();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      submitGuardRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (tokenFromUrl) removeQueryParamFromAddressBar('token');
  }, [tokenFromUrl]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    setErrorBanner(null);
    const errs: Record<string, string> = {};
    if (!token.trim()) errs.token = 'Password reset token is required.';
    const pwErr = validatePassword(password);
    if (pwErr) errs.password = pwErr;
    if (password !== confirmPassword) errs.confirmPassword = 'Passwords do not match.';
    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    submitGuardRef.current = true;
    setSubmitting(true);
    try {
      await apiFetch('/api/v1/auth/reset-password', {
        method: 'POST',
        body: { token: token.trim(), password },
        skipAuthRedirect: true,
      });
      if (!mountedRef.current) return;
      setDone(true);
    } catch (err) {
      if (!mountedRef.current) return;
      setFieldErrors(extractFieldErrors(err));
      const presented = presentAuthError(err);
      if (presented.retryAfterSeconds !== null) {
        cooldown.startCooldown(presented.retryAfterSeconds);
      }
      setErrorBanner({
        tone: presented.tone,
        message: presented.message,
      });
    } finally {
      submitGuardRef.current = false;
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  const bannerMessage =
    errorBanner && cooldown.isCoolingDown
      ? `${errorBanner.message} You can retry in ${cooldown.remainingSeconds}s.`
      : errorBanner?.message;

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Reset password</h1>

        {done ? (
          <>
            <Alert tone="success" className="mt-4">
              Your password has been updated. Sign in again with your new password.
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                Go to sign in
              </Link>
            </div>
          </>
        ) : (
          <form
            className="form-stack mt-6"
            onSubmit={handleSubmit}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
            {bannerMessage ? (
              <Alert tone={errorBanner?.tone ?? 'destructive'}>{bannerMessage}</Alert>
            ) : null}

            {!tokenFromUrl ? (
              <TextInput
                id="reset-token"
                label="Password reset token"
                required
                value={token}
                onChange={(e) => setToken(e.target.value)}
                error={fieldErrors.token}
              />
            ) : null}

            <TextInput
              id="reset-password"
              type="password"
              autoComplete="new-password"
              label="New password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              error={fieldErrors.password}
              hint="At least 12 characters."
            />

            <TextInput
              id="reset-confirm-password"
              type="password"
              autoComplete="new-password"
              label="Confirm new password"
              required
              value={confirmPassword}
              onChange={(e) => setConfirmPassword(e.target.value)}
              error={fieldErrors.confirmPassword}
            />

            <Button type="submit" loading={submitting} disabled={cooldown.isCoolingDown}>
              {cooldown.isCoolingDown ? `Wait ${cooldown.remainingSeconds}s` : 'Update password'}
            </Button>
          </form>
        )}
      </Card>
    </div>
  );
}
