import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function VerifyEmailPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.verifyEmail'));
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
        <h1 className="page-title page-title-md">
          {t('auth.verifyEmail.title')}
        </h1>

        {status === 'verifying' ? (
          <Alert tone="info" className="mt-4">
            {t('auth.verifyEmail.verifying')}
          </Alert>
        ) : null}

        {status === 'verified' ? (
          <>
            <Alert tone="success" className="mt-4">
              {t('auth.verifyEmail.verifiedSuccess')}
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                {t('auth.verifyEmail.loginNow')}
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
            <p className="text-sm text-muted m-0">
              {t('auth.verifyEmail.resendPrompt')}
            </p>
            {resendSent ? (
              <Alert tone="success">
                {t('auth.verifyEmail.resendSuccess')}
              </Alert>
            ) : null}
            <TextInput
              id="resend-email"
              type="email"
              label={t('auth.verifyEmail.emailLabel')}
              required
              value={resendEmail}
              onChange={(e) => setResendEmail(e.target.value)}
              error={resendError ?? undefined}
            />
            <Button type="submit" loading={resending}>
              {t('auth.verifyEmail.resendSubmit')}
            </Button>
          </form>
        ) : null}
      </Card>
    </div>
  );
}
