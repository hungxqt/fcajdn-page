import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail, validateName, validatePassword } from '../../lib/validation';

export function RegisterPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.register'));
  const { register } = useAuth();

  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [subscribe, setSubscribe] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [registeredEmail, setRegisteredEmail] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const localErrs: Record<string, string> = {};
    const nameErr = validateName(name);
    if (nameErr) localErrs.name = nameErr;
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    const pwErr = validatePassword(password);
    if (pwErr) localErrs.password = pwErr;

    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await register({
        name,
        email,
        password,
        subscribe_event_announcements: subscribe,
      });
      setRegisteredEmail(email.trim());
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  if (registeredEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="page-title page-title-md">
            {t('auth.register.successTitle')}
          </h1>
          <Alert tone="success" className="mt-4">
            {t('auth.register.successBodyPrefix')} <strong>{registeredEmail}</strong>{' '}
            {t('auth.register.successBodySuffix')}
          </Alert>
          <div className="flex items-center gap-2 mt-6 flex-wrap">
            <Link to="/login" className="btn btn-primary">
              {t('auth.register.goToLogin')}
            </Link>
            <Link to="/verify-email" className="btn btn-secondary">
              {t('auth.register.resendVerification')}
            </Link>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {t('auth.register.title')}
        </h1>
        <p className="page-subtitle">
          {t('auth.register.subtitle')}
        </p>

        <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="reg-name"
            autoComplete="name"
            label={t('auth.register.nameLabel')}
            required
            placeholder={t('auth.register.namePlaceholder')}
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={fieldErrors.name}
          />

          <TextInput
            id="reg-email"
            type="email"
            autoComplete="email"
            label={t('auth.register.emailLabel')}
            required
            placeholder={t('auth.register.emailPlaceholder')}
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            error={fieldErrors.email}
          />

          <TextInput
            id="reg-password"
            type="password"
            autoComplete="new-password"
            label={t('auth.register.passwordLabel')}
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={fieldErrors.password}
            hint={t('auth.register.passwordHint')}
          />

          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={subscribe}
              onChange={(e) => setSubscribe(e.target.checked)}
            />
            <span>{t('auth.register.subscribeLabel')}</span>
          </label>

          <Button type="submit" size="lg" loading={submitting} className="mt-2">
            {t('auth.register.submitButton')}
          </Button>

          <div className="text-xs text-subtle">
            {t('auth.register.haveAccountPrefix')}{' '}
            <Link to="/login" className="text-primary font-medium link-underline">
              {t('auth.register.loginNowLink')}
            </Link>
          </div>
        </form>
      </Card>
    </div>
  );
}
