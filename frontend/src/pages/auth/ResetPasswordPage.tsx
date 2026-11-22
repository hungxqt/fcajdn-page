import { useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validatePassword } from '../../lib/validation';

export function ResetPasswordPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.resetPassword'));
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
    if (!token.trim()) errs.token = t('auth.resetPassword.missingToken');
    const pwErr = validatePassword(password);
    if (pwErr) errs.password = pwErr;
    if (password !== confirmPassword) errs.confirmPassword = t('auth.resetPassword.confirmMismatch');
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
        <h1 className="page-title page-title-md">
          {t('auth.resetPassword.title')}
        </h1>

        {done ? (
          <>
            <Alert tone="success" className="mt-4">
              {t('auth.resetPassword.doneAlert')}
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                {t('auth.resetPassword.goToLogin')}
              </Link>
            </div>
          </>
        ) : (
          <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            {!tokenFromUrl ? (
              <TextInput
                id="reset-token"
                label={t('auth.resetPassword.tokenLabel')}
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
              label={t('auth.resetPassword.newPasswordLabel')}
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              error={fieldErrors.password}
              hint={t('auth.resetPassword.newPasswordHint')}
            />

            <TextInput
              id="reset-confirm-password"
              type="password"
              autoComplete="new-password"
              label={t('auth.resetPassword.confirmPasswordLabel')}
              required
              value={confirmPassword}
              onChange={(e) => setConfirmPassword(e.target.value)}
              error={fieldErrors.confirmPassword}
            />

            <Button type="submit" loading={submitting}>
              {t('auth.resetPassword.submitButton')}
            </Button>
          </form>
        )}
      </Card>
    </div>
  );
}
