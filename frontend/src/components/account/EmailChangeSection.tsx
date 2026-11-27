import { useState, type FormEvent } from 'react';
import { useAuth } from '../../context/AuthContext';
import { ApiError, cancelEmailChange, requestEmailChange } from '../../lib/api';
import {
  extractFieldErrors,
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateEmail } from '../../lib/validation';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';
import { StepUpModal } from './StepUpModal';

export function EmailChangeSection({ stepUpError = null }: { stepUpError?: string | null } = {}) {
  const { user, setUserDirectly } = useAuth();

  const [newEmail, setNewEmail] = useState('');
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [errorMsg, setErrorMsg] = useState(stepUpError);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [stepUpState, setStepUpState] = useState<{
    details: StepUpRequiredDetails;
    newEmail: string;
  } | null>(null);

  if (!user) return null;

  const pending = user.pending_email_change ?? null;

  const executeRequestChange = async (trimmedEmail: string, afterStepUp = false) => {
    setSubmitting(true);
    try {
      const res = await requestEmailChange({
        ...(currentPassword ? { current_password: currentPassword } : {}),
        new_email: trimmedEmail,
      });
      setUserDirectly(res.user);
      setNewEmail('');
      setCurrentPassword('');
      setFieldErrors({});
      setSuccessMsg(
        res.message ||
          `A verification link has been sent to ${res.user.pending_email_change?.pending_email ?? trimmedEmail}. Open the link in the email to complete the address change.`,
      );
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpState({ details: stepUp, newEmail: trimmedEmail });
        return;
      }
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
      errs.new_email = 'New email must be different from your current email address.';
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    await executeRequestChange(trimmedEmail);
  };

  const handleCancelPending = async () => {
    setErrorMsg(null);
    setSuccessMsg(null);
    setCancelling(true);
    try {
      const updatedUser = await cancelEmailChange();
      setUserDirectly(updatedUser);
      setSuccessMsg('Pending email address change request canceled.');
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setCancelling(false);
    }
  };

  return (
    <>
    <Card id="email-change">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title mb-0">Change email address</h2>
          <p className="text-sm text-muted mt-1 mb-0">
            Current sign-in email: <strong className="text-primary">{user.email}</strong>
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
              Cancel request
            </Button>
          }
        >
          Waiting for confirmation to change to <strong>{pending.pending_email}</strong> (expires{' '}
          <span className="tabular-nums">{formatEventDateTime(pending.expires_at)}</span>). Open the
          link in your new inbox and confirm while signed in to this account.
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
          label="New email address"
          required
          placeholder="new.email@example.com"
          hint={
            pending
              ? 'Submitting a new request will replace the current pending request.'
              : 'We will send a verification link to the new inbox before the change takes effect.'
          }
          value={newEmail}
          onChange={(e) => setNewEmail(e.target.value)}
          error={fieldErrors.new_email}
        />

        {user.has_password ? (
          <TextInput
            id="email-change-current-password"
            type="password"
            autoComplete="current-password"
            label="Current password"
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={fieldErrors.current_password}
          />
        ) : null}

        <div className="flex justify-end">
          <Button type="submit" loading={submitting} disabled={cancelling}>
            Send verification link
          </Button>
        </div>
      </form>
    </Card>
    {stepUpState ? (
      <StepUpModal
        open
        action={stepUpState.details.action}
        allowedMethods={stepUpState.details.allowedMethods}
        resourceScope={stepUpState.newEmail}
        onClose={() => setStepUpState(null)}
        onVerified={async () => {
          const email = stepUpState.newEmail;
          setStepUpState(null);
          await executeRequestChange(email, true);
        }}
      />
    ) : null}
    </>
  );
}
