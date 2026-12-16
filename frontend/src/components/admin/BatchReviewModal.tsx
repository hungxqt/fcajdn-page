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
  const [snapshot] = useState(() => ({
    decision,
    eventId,
    eventTitle,
    registrationIds: [...registrationIds],
  }));
  const [reviewNote, setReviewNote] = useState('');
  const [noteError, setNoteError] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [confirmOverLimitRequired, setConfirmOverLimitRequired] = useState(false);
  const [overLimitBaseline, setOverLimitBaseline] = useState<{
    capacity: number | null;
    generalRegisteredCount: number | null;
  } | null>(null);
  const [overLimitResetNotice, setOverLimitResetNotice] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const isApprove = snapshot.decision === 'approve';
  const totalSelected = snapshot.registrationIds.length;
  const liveIdSet = new Set(registrationIds);
  const missingCount = snapshot.registrationIds.filter((id) => !liveIdSet.has(id)).length;
  const eventChanged = Boolean(eventId) && eventId !== snapshot.eventId;
  const hasStaleBatch = snapshot.registrationIds.length === 0 || missingCount > 0 || eventChanged;

  const generalNeeded = generalSelectedCount ?? totalSelected;
  const validCapacity = typeof capacity === 'number' && capacity > 0 ? capacity : null;
  const hasCapacityInfo =
    validCapacity !== null &&
    typeof generalRegisteredCount === 'number' &&
    generalRegisteredCount >= 0;
  const currentGeneralCount = hasCapacityInfo ? generalRegisteredCount : null;

  if (
    confirmOverLimitRequired &&
    overLimitBaseline !== null &&
    (validCapacity !== overLimitBaseline.capacity ||
      currentGeneralCount !== overLimitBaseline.generalRegisteredCount)
  ) {
    setConfirmOverLimitRequired(false);
    setOverLimitBaseline(null);
    setOverLimitResetNotice(
      'Event capacity counts changed while this dialog was open. Re-check projected capacity before confirming over the limit.',
    );
  }

  const projectedGeneral = hasCapacityInfo ? generalRegisteredCount + generalNeeded : 0;
  const overCapacity = validCapacity !== null && hasCapacityInfo && projectedGeneral > validCapacity;
  const remainingAfter = validCapacity !== null && hasCapacityInfo ? Math.max(0, validCapacity - projectedGeneral) : 0;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitting || hasStaleBatch) return;
    setSubmitError(null);
    setNoteError(null);
    setOverLimitResetNotice(null);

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
      const res = await batchReviewAdminRegistrations(snapshot.eventId, {
        decision: snapshot.decision,
        registration_ids: snapshot.registrationIds,
        ...(trimmed ? { review_note: trimmed } : {}),
        ...(isApprove && confirmOverLimitRequired ? { confirm_over_limit: true } : {}),
      });
      onSuccess(res);
    } catch (err) {
      if (isApprove && err instanceof ApiError && err.status === 409 && err.code === 'confirmation_required') {
        setConfirmOverLimitRequired(true);
        setOverLimitBaseline({
          capacity: validCapacity,
          generalRegisteredCount: currentGeneralCount,
        });
        setSubmitError(getFriendlyErrorMessage(err));
        return;
      }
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
            disabled={submitting || hasStaleBatch}
          >
            {isApprove ? <Check size={14} aria-hidden="true" /> : <X size={14} aria-hidden="true" />}
            {isApprove ? `Confirm approve (${totalSelected})` : `Confirm reject (${totalSelected})`}
          </Button>
        </>
      }
    >
      <form id="batch-review-form" className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
        {hasStaleBatch ? (
          <Alert tone="warning">
            {missingCount > 0
              ? `${missingCount} of ${totalSelected} selected ${totalSelected === 1 ? 'application is' : 'applications are'} no longer eligible or in this view. Your notes are preserved and submission is blocked to prevent sending a partial batch — cancel to review the updated list.`
              : 'The selected batch context changed while this dialog was open. Cancel and reopen to confirm your selection.'}
          </Alert>
        ) : null}
        {overLimitResetNotice ? <Alert tone="warning">{overLimitResetNotice}</Alert> : null}
        {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

        <div className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-sm text-text-strong">
            <strong>Event:</strong> {eventTitle || snapshot.eventTitle}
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

          {isApprove && hasCapacityInfo && validCapacity !== null ? (
            <>
              <div className="text-xs text-text-muted tabular-nums">
                Projected general capacity: {generalRegisteredCount} + {generalNeeded} ={' '}
                <strong className="text-text-strong">
                  {projectedGeneral} / {validCapacity}
                </strong>{' '}
                ({remainingAfter} remaining after approval)
              </div>
              <progress
                className={overCapacity ? 'progress-native is-over' : 'progress-native'}
                max={validCapacity}
                value={Math.min(projectedGeneral, validCapacity)}
                aria-label="Projected general capacity usage"
              />
            </>
          ) : null}
        </div>

        {isApprove && (overCapacity || confirmOverLimitRequired) ? (
          <Alert tone="warning">
            {confirmOverLimitRequired || validCapacity === null
              ? `Approving ${totalSelected} applications exceeds this event's target or venue limit. Click Confirm approve again to proceed over limit.`
              : `Approving ${generalNeeded} applications exceeds the target by ${projectedGeneral - validCapacity}. Target capacity is advisory and still permits approval once confirmed.`}
          </Alert>
        ) : null}

        {!isApprove ? (
          <Alert tone="warning">
            Rejecting sends the decision reason to each selected applicant by email. If any selected registrations were already approved, their seats are freed and their tickets &amp; QR codes are invalidated immediately. Rejected users may still apply again later unless restricted.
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
          aria-invalid={noteError ? 'true' : 'false'}
          onChange={(e) => {
            const next = e.target.value;
            setReviewNote(next);
            if (noteError && (isApprove || (countChars(next.trim()) > 0 && countChars(next.trim()) <= REVIEW_NOTE_MAX && !next.includes('\0')))) {
              setNoteError(null);
            }
          }}
          onBlur={() => {
            if (!isApprove && reviewNote.length > 0 && countChars(reviewNote.trim()) === 0) {
              setNoteError('Enter a rejection reason (1 to 1,000 characters).');
            }
          }}
          error={noteError ?? undefined}
          hint={
            isApprove
              ? 'Optional note applied to every approved registration in this batch.'
              : 'Required (1 to 1,000 characters). Applied and emailed to every rejected registration in this batch.'
          }
        />
      </form>
    </Modal>
  );
}

export function BatchReviewModal({ open, ...props }: BatchReviewModalProps) {
  const [wasOpen, setWasOpen] = useState(false);
  const [sessionSeq, setSessionSeq] = useState(0);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setSessionSeq((n) => n + 1);
    }
  }
  if (!open) return null;
  const resetKey = `${props.decision}-${props.eventId}-${sessionSeq}`;
  return <BatchReviewModalInner key={resetKey} {...props} />;
}