import { useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { TextareaField } from '@/components/ui/FormFields';
import { Modal } from '@/components/ui/Modal';
import { REVIEW_NOTE_MAX, countChars } from '@/lib/validation';

export interface ModerationConfirmModalProps {
  open: boolean;
  onClose: () => void;
  action: 'reject' | 'revoke';
  domain: 'attendee' | 'speaker';
  isPostApproval: boolean;
  subjectLabel?: string;
  note: string;
  onNoteChange: (value: string) => void;
  error?: string | null;
  onErrorChange?: (error: string | null) => void;
  conflictWarning?: string | null;
  confirmDisabled?: boolean;
  busy?: boolean;
  onConfirm: (trimmedNote: string) => void | Promise<void>;
}

function validateModerationNote(
  note: string,
  action: 'reject' | 'revoke',
): string | null {
  if (note.includes('\0')) {
    return 'The reason contains invalid characters.';
  }
  const trimmed = note.trim();
  const len = countChars(trimmed);
  if (len === 0) {
    return action === 'reject'
      ? `Enter a rejection reason (1 to ${REVIEW_NOTE_MAX} characters).`
      : `Enter a revocation reason (1 to ${REVIEW_NOTE_MAX} characters).`;
  }
  if (len > REVIEW_NOTE_MAX) {
    return `The reason must be no more than ${REVIEW_NOTE_MAX} characters.`;
  }
  return null;
}

export function ModerationConfirmModal({
  open,
  onClose,
  action,
  domain,
  isPostApproval,
  subjectLabel,
  note,
  onNoteChange,
  error,
  onErrorChange,
  conflictWarning,
  confirmDisabled = false,
  busy = false,
  onConfirm,
}: ModerationConfirmModalProps) {
  const fieldId = useId();
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);
  const [dirty, setDirty] = useState(false);

  const [prevSessionKey, setPrevSessionKey] = useState(`${open}:${action}`);
  const sessionKey = `${open}:${action}`;
  if (sessionKey !== prevSessionKey) {
    setPrevSessionKey(sessionKey);
    setDirty(false);
  }

  const title =
    action === 'reject'
      ? isPostApproval
        ? domain === 'attendee'
          ? 'Reject approved registration'
          : 'Reject approved proposal'
        : domain === 'attendee'
          ? 'Reject registration'
          : 'Reject speaker proposal'
      : domain === 'attendee'
        ? 'Revoke attendee participation'
        : 'Revoke speaker participation';

  const confirmLabel =
    action === 'reject'
      ? domain === 'attendee'
        ? 'Confirm rejection'
        : 'Reject proposal'
      : domain === 'attendee'
        ? 'Confirm revocation'
        : 'Revoke participation';

  const fieldLabel = action === 'reject' ? 'Rejection reason' : 'Revocation reason';
  const fieldHint =
    action === 'reject'
      ? 'Included in the email notification sent to the applicant. Between 1 and 1,000 characters.'
      : 'Included in the revocation email sent to the participant. Between 1 and 1,000 characters.';

  const impactItems: string[] = [];
  if (isPostApproval) {
    impactItems.push(
      domain === 'attendee'
        ? 'Cancels the confirmed attendance spot and frees one seat.'
        : 'Removes the approved talk from the agenda and frees the approved speaker slot.',
    );
    impactItems.push('Invalidates the issued ticket and QR code immediately.');
  } else {
    impactItems.push(
      domain === 'attendee'
        ? 'Declines the pending application without changing confirmed attendee capacity.'
        : 'Declines the proposal without consuming speaker capacity.',
    );
  }

  if (action === 'reject') {
    impactItems.push(
      'Allows the user to submit a new application or proposal later while submissions remain open (unless a separate restriction is already active).',
    );
  } else {
    impactItems.push(
      'Blocks all self-service attendee applications, speaker proposals, and co-speaker invitations for this user on this event across sessions until an admin lifts the restriction.',
    );
  }

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (confirmDisabled || busy) return;
    const validationErr = validateModerationNote(note, action);
    if (validationErr) {
      onErrorChange?.(validationErr);
      textareaRef.current?.focus();
      return;
    }
    onErrorChange?.(null);
    void onConfirm(note.trim());
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!busy) onClose();
      }}
      title={title}
      initialFocusRef={cancelButtonRef}
    >
      <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
        {conflictWarning ? <Alert tone="warning">{conflictWarning}</Alert> : null}

        {subjectLabel ? (
          <p className="ui-m-0 text-sm text-text-default">
            Target: <strong className="text-text-strong">{subjectLabel}</strong>
          </p>
        ) : null}

        <Alert
          tone={action === 'revoke' || isPostApproval ? 'destructive' : 'warning'}
          title={
            action === 'revoke'
              ? 'This action revokes self-service access for this event'
              : isPostApproval
                ? 'This cancels an already-approved participation'
                : 'This declines the current submission'
          }
        >
          <ul className="ui-m-0 ui-flex list-disc ui-flex-col ui-gap-1 pl-4 text-sm">
            {impactItems.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </Alert>

        <TextareaField
          ref={textareaRef}
          id={fieldId}
          name="review_note"
          label={fieldLabel}
          required
          rows={4}
          maxLength={REVIEW_NOTE_MAX}
          placeholder={
            action === 'reject'
              ? 'Explain clearly why this application or proposal is being rejected...'
              : 'Explain clearly why access is being revoked (required for audit log and email)...'
          }
          value={note}
          error={error ?? undefined}
          hint={fieldHint}
          persistentHint
          aria-invalid={error ? 'true' : 'false'}
          onChange={(e) => {
            const next = e.target.value;
            setDirty(true);
            onNoteChange(next);
            if (error && validateModerationNote(next, action) === null) {
              onErrorChange?.(null);
            }
          }}
          onBlur={() => {
            if (dirty || countChars(note.trim()) > 0) {
              onErrorChange?.(validateModerationNote(note, action));
            }
          }}
        />

        <div className="ui-flex ui-flex-wrap ui-justify-end ui-gap-2 pt-2">
          <Button
            ref={cancelButtonRef}
            type="button"
            variant="secondary"
            disabled={busy}
            onClick={onClose}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            variant={action === 'revoke' ? 'destructive' : 'destructive-outline'}
            loading={busy}
            disabled={busy || confirmDisabled}
          >
            {confirmLabel}
          </Button>
        </div>
      </form>
    </Modal>
  );
}
