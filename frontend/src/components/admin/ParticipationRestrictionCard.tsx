import { useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '@/components/ui/Alert';
import { Badge, Card } from '@/components/ui/Card';
import { Button } from '@/components/ui/Button';
import { TextareaField } from '@/components/ui/FormFields';
import { Modal } from '@/components/ui/Modal';
import { liftEventParticipationRestriction } from '@/lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '@/lib/errors';
import { formatEventDateTime } from '@/lib/format';
import { REVIEW_NOTE_MAX, countChars } from '@/lib/validation';
import type { LiftRestrictionResponse, ParticipationRestrictionView } from '@/types/api';

function validateLiftReason(reason: string): string | null {
  if (reason.includes('\0')) {
    return 'The reason contains invalid characters.';
  }
  const trimmed = reason.trim();
  const len = countChars(trimmed);
  if (len === 0) {
    return `Enter a reason for lifting this restriction (1 to ${REVIEW_NOTE_MAX} characters).`;
  }
  if (len > REVIEW_NOTE_MAX) {
    return `The reason must be no more than ${REVIEW_NOTE_MAX} characters.`;
  }
  return null;
}

export interface ParticipationRestrictionCardProps {
  eventId: string;
  userId: string;
  userName?: string | null;
  restriction: ParticipationRestrictionView | null | undefined;
  canLift: boolean;
  onLifted?: (result: LiftRestrictionResponse) => void | Promise<void>;
}

export function ParticipationRestrictionCard({
  eventId,
  userId,
  userName,
  restriction,
  canLift,
  onLifted,
}: ParticipationRestrictionCardProps) {
  const reasonFieldId = useId();
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);

  const [modalOpen, setModalOpen] = useState(false);
  const [reason, setReason] = useState('');
  const [reasonError, setReasonError] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  if (!restriction) return null;

  const isActive = restriction.status === 'active';
  const sourceLabel = restriction.source_type === 'speaker' ? 'Speaker proposal revoke' : 'Attendee registration revoke';

  const handleOpenLift = () => {
    setReason('');
    setReasonError(null);
    setDirty(false);
    setSubmitError(null);
    setModalOpen(true);
  };

  const handleCloseLift = () => {
    if (busy) return;
    setModalOpen(false);
    setDirty(false);
  };

  const handleSubmitLift = async (event: FormEvent) => {
    event.preventDefault();
    setSubmitError(null);
    const err = validateLiftReason(reason);
    if (err) {
      setReasonError(err);
      textareaRef.current?.focus();
      return;
    }

    setReasonError(null);
    setBusy(true);
    try {
      const response = await liftEventParticipationRestriction(eventId, userId, reason.trim());
      setModalOpen(false);
      setReason('');
      setDirty(false);
      await onLifted?.(response);
    } catch (error) {
      const fieldErrors = extractFieldErrors(error);
      if (fieldErrors.reason) {
        setReasonError(fieldErrors.reason);
      }
      setSubmitError(getFriendlyErrorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card className="ui-flex ui-flex-col ui-gap-3">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <div className="ui-flex ui-items-center ui-gap-2">
          <h3 className="ui-m-0 text-base font-semibold text-text-strong">
            Self-service restriction
          </h3>
          <Badge tone={isActive ? 'destructive' : 'outline'}>
            {isActive ? 'Active block' : 'Lifted'}
          </Badge>
        </div>
        {isActive && canLift ? (
          <Button variant="outline" size="sm" onClick={handleOpenLift}>
            Lift restriction
          </Button>
        ) : null}
      </div>

      {isActive ? (
        <Alert tone="destructive">
          <p className="ui-m-0">
            This user is currently blocked from self-service attendee registration, speaker proposals, and co-speaker invitations for this event ({sourceLabel}). Rejecting another record does not clear this block.
          </p>
        </Alert>
      ) : (
        <Alert tone="info">
          <p className="ui-m-0">
            A prior revocation restriction for this event was lifted. Self-service applications follow normal event eligibility rules.
          </p>
        </Alert>
      )}

      <dl className="ui-m-0 ui-grid grid-cols-1 ui-gap-2 text-sm sm:grid-cols-2">
        <div>
          <dt className="text-xs font-medium text-text-subtle">Source</dt>
          <dd className="ui-m-0 text-text-default">{sourceLabel}</dd>
        </div>
        <div>
          <dt className="text-xs font-medium text-text-subtle">Restricted at</dt>
          <dd className="ui-m-0 text-text-default">{formatEventDateTime(restriction.created_at)}</dd>
        </div>
        {restriction.created_by ? (
          <div>
            <dt className="text-xs font-medium text-text-subtle">Restricted by</dt>
            <dd className="ui-m-0 text-text-default">{restriction.created_by.name}</dd>
          </div>
        ) : null}
        {restriction.reason ? (
          <div className="sm:col-span-2">
            <dt className="text-xs font-medium text-text-subtle">Restriction reason</dt>
            <dd className="ui-m-0 whitespace-pre-wrap text-text-default">{restriction.reason}</dd>
          </div>
        ) : null}
        {restriction.lifted_at ? (
          <div>
            <dt className="text-xs font-medium text-text-subtle">Lifted at</dt>
            <dd className="ui-m-0 text-text-default">{formatEventDateTime(restriction.lifted_at)}</dd>
          </div>
        ) : null}
        {restriction.lifted_by ? (
          <div>
            <dt className="text-xs font-medium text-text-subtle">Lifted by</dt>
            <dd className="ui-m-0 text-text-default">{restriction.lifted_by.name}</dd>
          </div>
        ) : null}
        {restriction.lift_reason ? (
          <div className="sm:col-span-2">
            <dt className="text-xs font-medium text-text-subtle">Lift justification</dt>
            <dd className="ui-m-0 whitespace-pre-wrap text-text-default">{restriction.lift_reason}</dd>
          </div>
        ) : null}
      </dl>

      {isActive && !canLift ? (
        <p className="ui-m-0 text-xs text-text-subtle">
          Only a Global Admin can explicitly lift this self-service restriction.
        </p>
      ) : null}

      <Modal
        open={modalOpen}
        onClose={handleCloseLift}
        title="Lift self-service restriction"
        initialFocusRef={cancelBtnRef}
      >
        <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmitLift} noValidate>
          <p className="ui-m-0 text-sm text-text-default">
            Allow {userName ? <strong className="text-text-strong">{userName}</strong> : 'this user'} to apply again for this event through self-service flows (subject to open registration windows and application limits). Prior revoked records remain preserved as revoked.
          </p>

          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

          <TextareaField
            ref={textareaRef}
            id={reasonFieldId}
            name="lift_reason"
            label="Justification for lifting restriction"
            required
            rows={3}
            maxLength={REVIEW_NOTE_MAX}
            placeholder="Record why self-service access is being restored..."
            value={reason}
            error={reasonError ?? undefined}
            hint="Recorded in the admin audit log. Between 1 and 1,000 characters."
            persistentHint
            aria-invalid={reasonError ? 'true' : 'false'}
            onChange={(e) => {
              const next = e.target.value;
              setDirty(true);
              setReason(next);
              if (reasonError && validateLiftReason(next) === null) {
                setReasonError(null);
              }
            }}
            onBlur={() => {
              if (dirty || countChars(reason.trim()) > 0) {
                setReasonError(validateLiftReason(reason));
              }
            }}
          />

          <div className="ui-flex ui-flex-wrap ui-justify-end ui-gap-2 pt-2">
            <Button
              ref={cancelBtnRef}
              type="button"
              variant="secondary"
              disabled={busy}
              onClick={handleCloseLift}
            >
              Cancel
            </Button>
            <Button type="submit" variant="primary" loading={busy} disabled={busy}>
              Confirm lift restriction
            </Button>
          </div>
        </form>
      </Modal>
    </Card>
  );
}
