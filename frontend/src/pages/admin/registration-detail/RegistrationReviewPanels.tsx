import { CheckCircle2, XCircle } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, registrationStatusLabel } from '../../../lib/format';
import { REVIEW_NOTE_MAX } from '../../../lib/validation';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationReviewPanels({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const {
    registration,
    approveNote,
    setApproveNote,
    approveNoteError,
    setApproveNoteError,
    submitting,
    priorityModalOpen,
    handleApprove,
    openPriorityModal,
    rejectNote,
    setRejectNote,
    rejectNoteError,
    setRejectNoteError,
    handleReject,
  } = c;
  const { effectiveStatus, confirmedSourceText, approveCharCount, rejectCharCount, isPastOrInactiveEvent,
    canReviewPendingPublished, blockedLabel, canApproveWithPriorityOverride, hasActiveAllocatedExtraSlot } = d;
  if (!registration) return null;
  return (
    <>
    {registration.status !== 'pending' ? (
      <Card>
        <h2 className="card-subtitle">Review outcome</h2>
        <div className="flex flex-col gap-2 text-sm">
          <div>
            <strong>Current status:</strong>{' '}
            {registrationStatusLabel(effectiveStatus, registration.status)}
          </div>
          {confirmedSourceText ? (
            <div>
              <strong>Slot source:</strong> {confirmedSourceText}
            </div>
          ) : null}
          {registration.application?.reviewed_by ? (
            <div>
              <strong>Reviewer:</strong> {registration.application.reviewed_by.name}
            </div>
          ) : null}
          {registration.application?.reviewed_at ? (
            <div>
              <strong>Reviewed at:</strong>{' '}
              {formatEventDateTime(registration.application.reviewed_at)}
            </div>
          ) : null}
          {registration.application?.review_note ? (
            <div className="mt-2">
              <strong>Review note:</strong>
              <p className="text-muted mt-1 m-0 pre-wrap-break">
                {registration.application.review_note}
              </p>
            </div>
          ) : (
            <div className="text-muted">No review note.</div>
          )}
        </div>
      </Card>
    ) : canReviewPendingPublished ? (
      <div className="grid-2">
        <Card>
          <div className="flex items-center gap-2 mb-3">
            <CheckCircle2 size={18} />
            <h2 className="card-subtitle-inline">Approve attendance application</h2>
          </div>
          <p className="text-xs text-muted mb-3">
            {hasActiveAllocatedExtraSlot
              ? 'Approval will use the targeted extra slot allocated to this applicant, confirm their seat, and issue a QR ticket.'
              : `Approval will hold 1 general seat for the applicant (${registration.event.seats_remaining} seats left) and send a confirmation email.`}
          </p>
          <div className="flex flex-col gap-3">
            <TextareaField
              id="approve-review-note"
              label="Approval note (optional)"
              rows={4}
              placeholder="e.g. We look forward to welcoming you to the event..."
              value={approveNote}
              disabled={
                (!registration.review.can_approve && !canApproveWithPriorityOverride) ||
                isPastOrInactiveEvent ||
                submitting !== null
              }
              error={approveNoteError ?? undefined}
              hint={`Up to ${REVIEW_NOTE_MAX} characters (${approveCharCount}/${REVIEW_NOTE_MAX}).`}
              onChange={(e) => {
                setApproveNote(e.target.value);
                if (approveNoteError) setApproveNoteError(null);
              }}
            />
            {!registration.review.can_approve && blockedLabel ? (
              <p className="text-xs text-muted m-0">{blockedLabel}</p>
            ) : null}
            <div className="flex items-center gap-2 flex-wrap">
              <Button
                variant="primary"
                disabled={
                  !registration.review.can_approve ||
                  isPastOrInactiveEvent ||
                  submitting !== null
                }
                loading={submitting === 'approve' && !priorityModalOpen}
                onClick={handleApprove}
              >
                Approve application
              </Button>
              {canApproveWithPriorityOverride ? (
                <Button
                  variant="outline"
                  disabled={submitting !== null}
                  onClick={() => openPriorityModal()}
                >
                  Approve with priority override
                </Button>
              ) : null}
            </div>
          </div>
        </Card>

        <Card>
          <div className="flex items-center gap-2 mb-3">
            <XCircle size={18} />
            <h2 className="card-subtitle-inline">Reject attendance application</h2>
          </div>
          <p className="text-xs text-muted mb-3">
            Give a clear reason for rejection so the applicant can adjust if they want to apply again later.
          </p>
          <div className="flex flex-col gap-3">
            <TextareaField
              id="reject-review-note"
              label="Rejection reason"
              required
              rows={4}
              placeholder="e.g. Seats for this topic group are full..."
              value={rejectNote}
              disabled={!registration.review.can_reject || submitting !== null}
              error={rejectNoteError ?? undefined}
              hint={`Required, 1-${REVIEW_NOTE_MAX} characters (${rejectCharCount}/${REVIEW_NOTE_MAX}).`}
              onChange={(e) => {
                setRejectNote(e.target.value);
                if (rejectNoteError) setRejectNoteError(null);
              }}
            />
            <Button
              variant="destructive"
              disabled={!registration.review.can_reject || submitting !== null}
              loading={submitting === 'reject'}
              onClick={handleReject}
            >
              Reject application
            </Button>
          </div>
        </Card>
      </div>
    ) : null}
    </>
  );
}
