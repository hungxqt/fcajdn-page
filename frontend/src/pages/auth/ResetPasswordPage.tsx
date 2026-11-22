import { useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validatePassword } from '../../lib/validation';

export function ResetPasswordPage() {
  useDocumentTitle('Reset password');
  const [searchParams] = useSearchParams();
  const tokenFromUrl = searchParams.get('token')?.trim() ?? '';

  const [token, setToken] = useState(tokenFromUrl);
  const [password, setPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [done, setDone] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const errs: Record<string, string> = {};
    if (!token.trim()) errs.token = 'Password reset token is required.';
    const pwErr = validatePassword(password);
    if (pwErr) errs.password = pwErr;
    if (password !== confirmPassword) errs.confirmPassword = 'Passwords do not match.';
    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSubmitting(true);
    try {
      await apiFetch('/api/v1/auth/reset-password', {
        method: 'POST',
        body: { token: token.trim(), password },
        skipAuthRedirect: true,
      });
      setDone(true);
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          Reset password
        </h1>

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
          <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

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

            <Button type="submit" loading={submitting}>
              Update password
            </Button>
          </form>
        )}
      </Card>
    </div>
  );
}
