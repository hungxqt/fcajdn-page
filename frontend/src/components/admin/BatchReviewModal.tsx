import { useState, type FormEvent } from 'react';
import { Check, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { useI18n } from '../../i18n/I18nContext';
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
  const { t } = useI18n();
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
      setNoteError(t('admin.batchReview.errInvalidChars'));
      document.getElementById('batch-review-note')?.focus();
      return;
    }

    const trimmed = reviewNote.trim();
    const len = countChars(trimmed);
    if (!isApprove && len === 0) {
      setNoteError(t('admin.batchReview.errRejectNoteRange'));
      document.getElementById('batch-review-note')?.focus();
      return;
    }
    if (len > REVIEW_NOTE_MAX) {
      setNoteError(t('admin.batchReview.errNoteTooLong', { max: REVIEW_NOTE_MAX }));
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
          ? t('admin.batchReview.approveTitle', { count: totalSelected })
          : t('admin.batchReview.rejectTitle', { count: totalSelected })
      }
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            type="submit"
            form="batch-review-form"
            variant={isApprove ? 'primary' : 'destructive'}
            loading={submitting}
          >
            {isApprove ? <Check size={14} aria-hidden="true" /> : <X size={14} aria-hidden="true" />}
            {isApprove
              ? t('admin.batchReview.confirmApproveCount', { count: totalSelected })
              : t('admin.batchReview.confirmRejectCount', { count: totalSelected })}
          </Button>
        </>
      }
    >
      <form id="batch-review-form" className="form-stack" onSubmit={handleSubmit} noValidate>
        {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

        <div className="batch-review-summary">
          <div className="text-sm">
            <strong>{t('admin.batchReview.eventLabel')}</strong> {eventTitle}
          </div>
          <div className="text-sm text-muted">
            {t('admin.batchReview.selectedLabel')}{' '}
            <strong className="tabular-nums">{totalSelected}</strong>
            {extraSlotSelectedCount > 0 ? (
              <span>
                {' '}
                ({t('admin.batchReview.splitBefore')}{' '}
                <strong className="tabular-nums">{generalNeeded}</strong>{' '}
                {t('admin.batchReview.splitMiddle')}{' '}
                <strong className="tabular-nums">{extraSlotSelectedCount}</strong>{' '}
                {t('admin.batchReview.splitAfter')})
              </span>
            ) : null}
          </div>

          {isApprove && hasCapacityInfo ? (
            <>
              <div className="text-xs text-muted tabular-nums">
                {t('admin.batchReview.projectedLabel')} {generalRegisteredCount} + {generalNeeded} ={' '}
                <strong>
                  {projectedGeneral} / {capacity}
                </strong>{' '}
                {t('admin.batchReview.remainingAfter', { remaining: remainingAfter })}
              </div>
              <progress
                className={overCapacity ? 'batch-capacity-meter is-over' : 'batch-capacity-meter'}
                max={capacity}
                value={Math.min(projectedGeneral, capacity)}
                aria-label={t('admin.batchReview.meterAria')}
              />
            </>
          ) : null}
        </div>

        {isApprove && overCapacity ? (
          <Alert tone="warning">
            {t('admin.batchReview.overCapAlert', {
              needed: generalNeeded,
              open: Math.max(0, capacity - generalRegisteredCount),
            })}
          </Alert>
        ) : null}

        {!isApprove ? (
          <Alert tone="info">{t('admin.batchReview.rejectFifoInfo')}</Alert>
        ) : null}

        <TextareaField
          id="batch-review-note"
          name="review_note"
          label={
            isApprove
              ? t('admin.batchReview.approveNoteLabel')
              : t('admin.batchReview.rejectNoteLabel')
          }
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
              ? t('admin.batchReview.approveNoteHint')
              : t('admin.batchReview.rejectNoteHint')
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
