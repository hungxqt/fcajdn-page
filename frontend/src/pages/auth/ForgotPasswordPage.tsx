import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function ForgotPasswordPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.forgotPassword'));
  const [email, setEmail] = useState('');
  const [emailErr, setEmailErr] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateEmail(email);
    setEmailErr(err);
    if (err) return;

    setErrorMsg(null);
    setSubmitting(true);
    try {
      await apiFetch('/api/v1/auth/forgot-password', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      setSubmitted(true);
    } catch (apiErr) {
      setErrorMsg(getFriendlyErrorMessage(apiErr));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {t('auth.forgotPassword.title')}
        </h1>
        <p className="page-subtitle">
          {t('auth.forgotPassword.subtitle')}
        </p>

        {submitted ? (
          <>
            <Alert tone="success" className="mt-4">
              {t('auth.forgotPassword.submittedAlert')}
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                {t('auth.forgotPassword.backToLoginBtn')}
              </Link>
            </div>
          </>
        ) : (
          <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
            <TextInput
              id="forgot-email"
              type="email"
              label={t('auth.forgotPassword.emailLabel')}
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              error={emailErr ?? undefined}
            />
            <Button type="submit" loading={submitting}>
              {t('auth.forgotPassword.submitButton')}
            </Button>
            <Link to="/login" className="text-xs text-subtle link-underline">
              {t('auth.forgotPassword.backToLoginBtn')}
            </Link>
          </form>
        )}
      </Card>
    </div>
  );
}
