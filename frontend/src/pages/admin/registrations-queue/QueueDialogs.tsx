import { BatchReviewModal } from '../../../components/admin/BatchReviewModal';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE } from '../../../lib/format';
import { REVIEW_NOTE_MAX } from '../../../lib/validation';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueDialogs({ model }: { model: AdminRegistrationsQueueModel }) {
  const { priorityModal, setPriorityModal, overrideReason, setOverrideReason, overrideReviewNote,
    setOverrideReviewNote, overrideFieldErrors, setOverrideFieldErrors, overrideFormError,
    overrideSubmitting, grantTarget, setGrantTarget, grantReason, setGrantReason, grantError,
    setGrantError, grantSubmitting, handlePriorityOverrideSubmit, handleGrantExtraSubmit,
    singleEventSummary, batchDecision, setBatchDecision, effectiveSelectedIds,
    generalSelectedCount, extraSlotSelectedCount, handleBatchSuccess, load } = model;
  return (
<>
      {singleEventSummary ? (
        <BatchReviewModal
          open={batchDecision !== null}
          decision={batchDecision ?? 'approve'}
          eventId={singleEventSummary.id}
          eventTitle={singleEventSummary.title}
          registrationIds={effectiveSelectedIds}
          generalSelectedCount={generalSelectedCount}
          extraSlotSelectedCount={extraSlotSelectedCount}
          capacity={singleEventSummary.capacity}
          generalRegisteredCount={
            singleEventSummary.general_registered_count ?? singleEventSummary.registered_count
          }
          onClose={() => setBatchDecision(null)}
          onSuccess={(res) => {
            void handleBatchSuccess(res);
          }}
          onConflictRefresh={() => {
            void load();
          }}
        />
      ) : null}
      <Modal
        open={priorityModal !== null}
        title="Confirm priority override approval"
        onClose={() => !overrideSubmitting && setPriorityModal(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setPriorityModal(null)}
              disabled={overrideSubmitting}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="priority-override-queue-form"
              loading={overrideSubmitting}
            >
              Confirm out-of-order approval
            </Button>
          </>
        }
      >
        <form
          id="priority-override-queue-form"
          className="form-stack"
          onSubmit={handlePriorityOverrideSubmit}
          noValidate
        >
          {overrideFormError ? <Alert tone="destructive">{overrideFormError}</Alert> : null}
          <Alert tone="warning">
            Applicant <strong>{priorityModal?.item.applicant.name}</strong>
            {priorityModal?.priorityRank ? ` is ranked #${priorityModal.priorityRank}` : ''}
            {priorityModal?.aheadCount
              ? ` (${priorityModal.aheadCount} eligible applicants who applied earlier are still pending review)`
              : ''}
            . This decision and the required reason are saved permanently in the priority audit log.
          </Alert>
          <TextareaField
            id="queue-override-reason"
            label="Reason for priority override"
            required
            rows={3}
            placeholder="e.g. Guest speaker from an academic partner needs to confirm the flight schedule first..."
            value={overrideReason}
            onChange={(e) => {
              setOverrideReason(e.target.value);
              if (overrideFieldErrors.override_reason) {
                setOverrideFieldErrors((prev) => ({ ...prev, override_reason: '' }));
              }
            }}
            error={overrideFieldErrors.override_reason || undefined}
            hint="Required, 1 to 500 characters."
          />
          <TextareaField
            id="queue-override-review-note"
            label="Approval note for the applicant (optional)"
            rows={2}
            value={overrideReviewNote}
            onChange={(e) => {
              setOverrideReviewNote(e.target.value);
              if (overrideFieldErrors.review_note) {
                setOverrideFieldErrors((prev) => ({ ...prev, review_note: '' }));
              }
            }}
            error={overrideFieldErrors.review_note || undefined}
            hint={`Up to ${REVIEW_NOTE_MAX} characters.`}
          />
        </form>
      </Modal>

      <Modal
        open={grantTarget !== null}
        title="Allocate targeted extra slot"
        onClose={() => !grantSubmitting && setGrantTarget(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantTarget(null)}
              disabled={grantSubmitting}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="queue-grant-extra-form"
              loading={grantSubmitting}
            >
              Confirm extra slot
            </Button>
          </>
        }
      >
        <form
          id="queue-grant-extra-form"
          className="form-stack"
          onSubmit={handleGrantExtraSubmit}
          noValidate
        >
          <Alert tone="info">{EXTRA_SLOT_PENDING_NOTICE}</Alert>
          {grantTarget ? (
            <p className="text-sm text-muted m-0">
              Applicant: <strong>{grantTarget.applicant.name}</strong> ({grantTarget.applicant.email})
              · Event: <strong>{grantTarget.event.title}</strong>
            </p>
          ) : null}
          <TextareaField
            id="queue-grant-extra-reason"
            label="Reason for allocating extra slot"
            required
            rows={3}
            placeholder="Enter the reason for allocating a targeted extra slot (1 to 500 characters)..."
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantError) setGrantError(null);
            }}
            error={grantError ?? undefined}
            hint="Required, 1 to 500 characters (admin-only, internal)."
          />
        </form>
      </Modal>
</>
  );
}
