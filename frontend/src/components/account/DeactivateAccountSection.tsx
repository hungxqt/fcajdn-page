import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { ApiError, deactivateMyAccount } from '../../lib/api';
import {
  extractFieldErrors,
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput, TextareaField } from '../ui/FormFields';
import { StepUpModal } from './StepUpModal';
import { useAccountFormDisclosure } from './accountFocus';

export function DeactivateAccountSection() {
  const { user, logout } = useAuth();
  const navigate = useNavigate();

  const { open: deactivateOpen, setOpen: setDeactivateOpen, triggerRef: deactivateTriggerRef, panelRef: deactivatePanelRef } =
    useAccountFormDisclosure();
  const [currentPassword, setCurrentPassword] = useState('');
  const [reason, setReason] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [stepUpDetails, setStepUpDetails] = useState<StepUpRequiredDetails | null>(null);

  if (!user) return null;

  const closeForm = () => {
    if (submitting) return;
    setErrorMsg(null);
    setFieldErrors({});
    setCurrentPassword('');
    setReason('');
    setDeactivateOpen(false);
  };

  const executeDeactivate = async (afterStepUp = false) => {
    setSubmitting(true);
    try {
      await deactivateMyAccount({
        ...(currentPassword ? { current_password: currentPassword } : {}),
        reason,
      });
      await logout({ localOnly: true });
      navigate('/login', {
        replace: true,
        state: { accountDeactivated: true },
      });
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpDetails(stepUp);
        return;
      }
      const mappedFields = extractFieldErrors(err);
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_current_password' || err.code === 'invalid_credentials') &&
        !mappedFields.current_password
      ) {
        mappedFields.current_password = getFriendlyErrorMessage(err);
      }
      setFieldErrors(mappedFields);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const errs: Record<string, string> = {};
    if (reason.trim().length > 500) {
      errs.reason = 'Reason must be no more than 500 characters.';
    }
    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    await executeDeactivate();
  };

  return (
    <>
      <Card id="deactivate-account" className="danger-zone-card">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <h2 className="section-title mb-0">Permanently deactivate account</h2>
          <Button
            ref={deactivateTriggerRef}
            type="button"
            variant="destructive-outline"
            disabled={submitting}
            aria-expanded={deactivateOpen}
            aria-controls="deactivate-account-form"
            onClick={deactivateOpen ? closeForm : () => setDeactivateOpen(true)}
          >
            Deactivate account
          </Button>
        </div>

        <div id="deactivate-account-form" ref={deactivatePanelRef} hidden={!deactivateOpen} className="pt-4">
          <form className="form-stack" onSubmit={handleSubmit} noValidate>
            <div>
              <p className="text-sm text-muted m-0">
                This action cannot be undone. When you deactivate your account:
              </p>
              <ul className="text-sm text-muted mt-2 mb-0 ps-7">
                <li>All current sessions will be revoked, and you will not be able to sign in again.</li>
                <li>Your upcoming event applications, registrations, and speaker proposals will be canceled.</li>
                <li>The last active admin account cannot deactivate itself.</li>
              </ul>
            </div>
            <Alert tone="destructive">
              After confirmation, the account <strong>{user.email}</strong> will be permanently
              deactivated, and your session will end immediately.
            </Alert>

            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            {user.has_password ? (
              <TextInput
                id="deactivate-current-password"
                type="password"
                autoComplete="current-password"
                label="Current password"
                required
                value={currentPassword}
                onChange={(e) => setCurrentPassword(e.target.value)}
                error={fieldErrors.current_password}
              />
            ) : null}

            <TextareaField
              id="deactivate-reason"
              label="Reason for deactivation (optional)"
              maxLength={500}
              rows={3}
              placeholder="For example: I no longer use this email address..."
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              error={fieldErrors.reason}
            />

            <div className="flex items-center justify-end gap-2 flex-wrap mt-2">
              <Button
                type="button"
                variant="secondary"
                disabled={submitting}
                onClick={closeForm}
              >
                Keep account
              </Button>
              <Button type="submit" variant="destructive" loading={submitting}>
                Confirm deactivation
              </Button>
            </div>
          </form>
        </div>
      </Card>

      {stepUpDetails ? (
        <StepUpModal
          open
          action={stepUpDetails.action}
          allowedMethods={stepUpDetails.allowedMethods}
          onClose={() => setStepUpDetails(null)}
          onVerified={async () => {
            setStepUpDetails(null);
            await executeDeactivate(true);
          }}
        />
      ) : null}
    </>
  );
}
