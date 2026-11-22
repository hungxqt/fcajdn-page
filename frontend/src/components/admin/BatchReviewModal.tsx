import { useState, type FormEvent } from 'react';
import { Check, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { ApiError, batchReviewAdminRegistrations } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { countChars } from '../../lib/validation';
import type { BatchReviewDecision, BatchReviewRegistrationsView } from '../../types/api';

export interface BatchReviewModalProps {
  open: boolean;
  decision: BatchReviewDecision;
  eventId: string;
  eventTitle: string;
  registrationIds: string[];
  generalSelectedCount?: number;
  extraSlotSelectedCount?: number;
  capacity?: number | null;
  generalRegisteredCount?: number | null;
  onClose: () => void;
  onSuccess: (result: BatchReviewRegistrationsView) => void;
  onConflictRefresh?: () => void;
}

const REVIEW_NOTE_MAX = 1000;

function BatchReviewModalInner({
  decision,
  eventId,
  eventTitle,
  registrationIds,
  generalSelectedCount,
  extraSlotSelectedCount = 0,
  capacity,
  generalRegisteredCount,
  onClose,
  onSuccess,
  onConflictRefresh,
}: Omit<BatchReviewModalProps, 'open'>) {
  const [reviewNote, setReviewNote] = useState('');
  const [noteError, setNoteError] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const isApprove = decision === 'approve';
  const totalSelected = registrationIds.length;
  const generalNeeded = generalSelectedCount ?? totalSelected;
  const hasCapacityInfo =
    typeof capacity === 'number' &&
    capacity > 0 &&
    typeof generalRegisteredCount === 'number' &&
    generalRegisteredCount >= 0;
  const projectedGeneral = hasCapacityInfo ? generalRegisteredCount + generalNeeded : 0;
  const overCapacity = hasCapacityInfo && projectedGeneral > capacity;
  const remainingAfter = hasCapacityInfo ? Math.max(0, capacity - projectedGeneral) : 0;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSubmitError(null);
    setNoteError(null);

    if (reviewNote.includes('\0')) {
      setNoteError('Review note contains an invalid character.');
      document.getElementById('batch-review-note')?.focus();
      return;
    }

    const trimmed = reviewNote.trim();
    const len = countChars(trimmed);
    if (!isApprove && len === 0) {
      setNoteError('Enter a rejection reason (1 to 1,000 characters).');
      document.getElementById('batch-review-note')?.focus();
      return;
    }
    if (len > REVIEW_NOTE_MAX) {
      setNoteError(`Review note must be no more than ${REVIEW_NOTE_MAX} characters.`);
      document.getElementById('batch-review-note')?.focus();
      return;
    }

    setSubmitting(true);
    try {
      const res = await batchReviewAdminRegistrations(eventId, {
        decision,
        registration_ids: registrationIds,
        ...(trimmed ? { review_note: trimmed } : {}),
      });
      onSuccess(res);
    } catch (err) {
      const fieldErrors = extractFieldErrors(err);
      if (fieldErrors.review_note) {
        setNoteError(fieldErrors.review_note);
      }
      setSubmitError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        onConflictRefresh?.();
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open
      title={
        isApprove
          ? `Batch approve (${totalSelected} applications)`
          : `Batch reject (${totalSelected} applications)`
      }
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="submit"
            form="batch-review-form"
            variant={isApprove ? 'primary' : 'destructive'}
            loading={submitting}
          >
            {isApprove ? <Check size={14} aria-hidden="true" /> : <X size={14} aria-hidden="true" />}
            {isApprove ? `Confirm approve (${totalSelected})` : `Confirm reject (${totalSelected})`}
          </Button>
        </>
      }
    >
      <form id="batch-review-form" className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
        {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

        <div className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-sm text-text-strong">
            <strong>Event:</strong> {eventTitle}
          </div>
          <div className="text-sm text-text-muted">
            Selected applications: <strong className="tabular-nums text-text-strong">{totalSelected}</strong>
            {extraSlotSelectedCount > 0 ? (
              <span>
                {' '}
                (<strong className="tabular-nums text-text-strong">{generalNeeded}</strong> general capacity +{' '}
                <strong className="tabular-nums text-text-strong">{extraSlotSelectedCount}</strong> targeted extra slot)
              </span>
            ) : null}
          </div>

          {isApprove && hasCapacityInfo ? (
            <>
              <div className="text-xs text-text-muted tabular-nums">
                Projected general capacity: {generalRegisteredCount} + {generalNeeded} ={' '}
                <strong className="text-text-strong">
                  {projectedGeneral} / {capacity}
                </strong>{' '}
                ({remainingAfter} remaining after approval)
              </div>
              <progress
                className={overCapacity ? 'progress-native is-over' : 'progress-native'}
                max={capacity}
                value={Math.min(projectedGeneral, capacity)}
                aria-label="Projected general capacity usage"
              />
            </>
          ) : null}
        </div>

        {isApprove && overCapacity ? (
          <Alert tone="warning">
            Selecting {generalNeeded} general applications exceeds the {Math.max(0, capacity - generalRegisteredCount)} remaining general seats. Only applications with targeted extra slots can exceed general capacity.
          </Alert>
        ) : null}

        {!isApprove ? (
          <Alert tone="info">
            Rejecting pending applications does not hold general capacity; any eligible waitlisted applicants may advance under FIFO rules.
          </Alert>
        ) : null}

        <TextareaField
          id="batch-review-note"
          name="review_note"
          label={isApprove ? 'Approval note (optional)' : 'Rejection reason (required)'}
          required={!isApprove}
          maxLength={REVIEW_NOTE_MAX}
          autoFocus={!isApprove}
          disabled={submitting}
          value={reviewNote}
          onChange={(e) => {
            setReviewNote(e.target.value);
            if (noteError) {
              setNoteError(null);
            }
          }}
          error={noteError ?? undefined}
          hint={
            isApprove
              ? 'Optional note applied to every approved registration in this batch.'
              : 'Required (1 to 1,000 characters). Applied to every rejected registration in this batch.'
          }
        />
      </form>
    </Modal>
  );
}

export function BatchReviewModal({ open, ...props }: BatchReviewModalProps) {
  if (!open || props.registrationIds.length === 0) return null;
  const resetKey = `${props.decision}-${props.eventId}-${props.registrationIds.join(',')}`;
  return <BatchReviewModalInner key={resetKey} {...props} />;
}