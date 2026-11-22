import { useState, type FormEvent } from 'react';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, cancelEmailChange, requestEmailChange } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateEmail } from '../../lib/validation';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';

export function EmailChangeSection() {
  const { user, setUserDirectly } = useAuth();
  const { t } = useI18n();

  const [newEmail, setNewEmail] = useState('');
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const pending = user.pending_email_change ?? null;

  const handleRequestChange = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);

    const trimmedEmail = newEmail.trim();
    const errs: Record<string, string> = {};
    const emailErr = validateEmail(trimmedEmail);
    if (emailErr) {
      errs.new_email = emailErr;
    } else if (trimmedEmail.toLowerCase() === user.email.toLowerCase()) {
      errs.new_email = t('me.account.emailChange.sameEmailError');
    }
    if (!currentPassword) {
      errs.current_password = t('me.account.currentPasswordRequired');
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSubmitting(true);
    try {
      const res = await requestEmailChange(currentPassword, trimmedEmail);
      setUserDirectly(res.user);
      setNewEmail('');
      setCurrentPassword('');
      setFieldErrors({});
      setSuccessMsg(
        res.message ||
          t('me.account.emailChange.sentFallback', {
            email: res.user.pending_email_change?.pending_email ?? trimmedEmail,
          }),
      );
    } catch (err) {
      const mappedFields = extractFieldErrors(err);
      if (err instanceof ApiError) {
        if (
          (err.code === 'same_as_current' || err.code === 'email_already_exists') &&
          !mappedFields.new_email
        ) {
          mappedFields.new_email = getFriendlyErrorMessage(err);
        }
        if (err.code === 'invalid_current_password' && !mappedFields.current_password) {
          mappedFields.current_password = getFriendlyErrorMessage(err);
        }
      }
      setFieldErrors(mappedFields);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleCancelPending = async () => {
    setErrorMsg(null);
    setSuccessMsg(null);
    setCancelling(true);
    try {
      const updatedUser = await cancelEmailChange();
      setUserDirectly(updatedUser);
      setSuccessMsg(t('me.account.emailChange.cancelledMsg'));
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setCancelling(false);
    }
  };

  return (
    <Card id="email-change">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title mb-0">{t('me.account.emailChange.title')}</h2>
          <p className="text-sm text-muted mt-1 mb-0">
            {t('me.account.emailChange.currentEmailLabel')}{' '}
            <strong className="text-primary">{user.email}</strong>
          </p>
        </div>
      </div>

      {pending ? (
        <Alert
          tone="info"
          className="mt-4"
          action={
            <Button
              type="button"
              size="sm"
              variant="outline"
              loading={cancelling}
              disabled={submitting}
              onClick={() => void handleCancelPending()}
            >
              {t('me.account.emailChange.cancelRequestBtn')}
            </Button>
          }
        >
          {t('me.account.emailChange.pendingAlertPrefix')}{' '}
          <strong>{pending.pending_email}</strong> {t('me.account.emailChange.pendingExpiresAt')}{' '}
          <span className="tabular-nums">{formatEventDateTime(pending.expires_at)}</span>
          {t('me.account.emailChange.pendingAlertSuffix')}
        </Alert>
      ) : null}

      <form className="form-stack mt-4" onSubmit={handleRequestChange} noValidate>
        {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
        {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

        <TextInput
          id="email-change-new-email"
          type="email"
          autoComplete="email"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          label={t('me.account.emailChange.newEmailLabel')}
          required
          placeholder={t('me.account.emailChange.newEmailPlaceholder')}
          hint={
            pending
              ? t('me.account.emailChange.newEmailHintPending')
              : t('me.account.emailChange.newEmailHintDefault')
          }
          value={newEmail}
          onChange={(e) => setNewEmail(e.target.value)}
          error={fieldErrors.new_email}
        />

        <TextInput
          id="email-change-current-password"
          type="password"
          autoComplete="current-password"
          label={t('me.account.emailChange.currentPasswordLabel')}
          required
          value={currentPassword}
          onChange={(e) => setCurrentPassword(e.target.value)}
          error={fieldErrors.current_password}
        />

        <div className="flex justify-end">
          <Button type="submit" loading={submitting} disabled={cancelling}>
            {t('me.account.emailChange.submitBtn')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
