import { useState, type FormEvent } from 'react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { TextareaField } from '../ui/FormFields';
import { countChars, REGISTRATION_REASON_MAX, REGISTRATION_REASON_MIN, validateRegistrationReason } from '../../lib/validation';
import { ProfileIncompleteNotice } from './ProfileIncompleteNotice';
import type { UserView } from '../../types/api';

export function RegistrationApplicationModal({
  open, eventTitle, user, isReapply = false, notice = null, missingProfileItems = null, onUpdateProfile,
  submitting, formError, fieldErrors, onClose, onSubmit,
}: {
  open: boolean;
  eventTitle: string;
  user: UserView;
  isReapply?: boolean;
  notice?: string | null;
  /** Set when the API reported `profile_incomplete`: shows the profile notice instead of navigating away. */
  missingProfileItems?: string[] | null;
  onUpdateProfile?: () => void;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onClose: () => void;
  onSubmit: (reason: string) => Promise<void> | void;
}) {
  const [reason, setReason] = useState('');
  const [localError, setLocalError] = useState<string | null>(null);
  if (!open) return null;

  const trimmedLength = countChars(reason.trim());
  const reasonError = localError ?? fieldErrors.reason;
  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const error = validateRegistrationReason(reason);
    if (error) {
      setLocalError(error);
      document.getElementById('registration-reason')?.focus();
      return;
    }
    setLocalError(null);
    await onSubmit(reason.trim());
  };

  return (
    <Modal
      open={open}
      title={isReapply ? 'Submit another registration' : 'Register for event'}
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button size="lg" variant="secondary" onClick={onClose} disabled={submitting}>Cancel</Button>
          <Button size="lg" type="submit" form="registration-apply-form" loading={submitting}>
            Submit registration
          </Button>
        </>
      }
    >
      <form id="registration-apply-form" className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
        <p className="ui-m-0 text-text-muted">Event: <strong className="text-text-strong">{eventTitle}</strong></p>
        <p className="ui-m-0 text-sm text-text-muted">Registering as {user.name} ({user.email})</p>
        {missingProfileItems && onUpdateProfile ? (
          <ProfileIncompleteNotice missingItems={missingProfileItems} onUpdateProfile={onUpdateProfile} />
        ) : null}
        {notice ? <Alert tone="warning">{notice}</Alert> : null}
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}
        <TextareaField
          autoFocus
          id="registration-reason"
          label="Reason for attending"
          required
          rows={4}
          placeholder="Briefly share what you hope to get from the event…"
          value={reason}
          onBlur={() => setLocalError(validateRegistrationReason(reason))}
          onChange={(event) => { setReason(event.target.value); if (localError) setLocalError(null); }}
          error={reasonError}
          hint={`${trimmedLength}/${REGISTRATION_REASON_MAX} characters (${REGISTRATION_REASON_MIN} minimum).`}
        />
      </form>
    </Modal>
  );
}
