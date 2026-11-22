import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE } from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function RegistrationDetailDialogs({ controller: c }: { controller: RegistrationDetailController; }) {
  const { registration, priorityModalOpen, submitting, setPriorityModalOpen, handlePriorityOverrideSubmit,
    overrideModalError, overrideRankHint, overrideReason, setOverrideReason, overrideReasonError, setOverrideReasonError,
    grantModalOpen, grantSubmitting, setGrantModalOpen, handleGrantExtraSubmit, grantReason,
    setGrantReason, grantError, setGrantError, revokeModalOpen, revokeSubmitting, setRevokeModalOpen,
    handleRevokeExtraSubmit, revokeReason, setRevokeReason, revokeError, setRevokeError } = c;
  if (!registration) return null;
  return (
    <>
    <Modal
      open={priorityModalOpen}
      title="Confirm priority override approval"
      onClose={() => submitting === null && setPriorityModalOpen(false)}
      footer={
        <>
          <Button
            variant="secondary"
            onClick={() => setPriorityModalOpen(false)}
            disabled={submitting !== null}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            form="detail-priority-override-form"
            loading={submitting === 'approve'}
          >
            Confirm out-of-order approval
          </Button>
        </>
      }
    >
      <form
        id="detail-priority-override-form"
        className="form-stack"
        onSubmit={handlePriorityOverrideSubmit}
        noValidate
      >
        {overrideModalError ? <Alert tone="destructive">{overrideModalError}</Alert> : null}
        <Alert tone="warning">
          Applicant <strong>{registration.applicant.name}</strong>
          {overrideRankHint.rank ? ` is ranked #${overrideRankHint.rank}` : ''}
          {overrideRankHint.ahead
            ? ` (${overrideRankHint.ahead} eligible applicants who applied earlier are still pending review)`
            : ''}
          . The override reason is saved permanently in the audit log.
        </Alert>
        <TextareaField
          id="detail-priority-override-reason"
          label="Reason for priority override"
          required
          rows={3}
          placeholder="Enter the reason for the priority override (1 to 500 characters)..."
          value={overrideReason}
          onChange={(e) => {
            setOverrideReason(e.target.value);
            if (overrideReasonError) setOverrideReasonError(null);
          }}
          error={overrideReasonError ?? undefined}
          hint="Required, 1 to 500 characters."
        />
      </form>
    </Modal>

    <Modal
      open={grantModalOpen}
      title="Allocate targeted extra slot"
      onClose={() => !grantSubmitting && setGrantModalOpen(false)}
      footer={
        <>
          <Button
            variant="secondary"
            onClick={() => setGrantModalOpen(false)}
            disabled={grantSubmitting}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            form="detail-grant-extra-form"
            loading={grantSubmitting}
          >
            Confirm extra slot
          </Button>
        </>
      }
    >
      <form
        id="detail-grant-extra-form"
        className="form-stack"
        onSubmit={handleGrantExtraSubmit}
        noValidate
      >
        <Alert tone="info">{EXTRA_SLOT_PENDING_NOTICE}</Alert>
        <TextareaField
          id="detail-grant-extra-reason"
          label="Reason for allocating extra slot"
          required
          rows={3}
          placeholder="Enter the reason for allocating a targeted extra slot to this applicant (1 to 500 characters)..."
          value={grantReason}
          onChange={(e) => {
            setGrantReason(e.target.value);
            if (grantError) setGrantError(null);
          }}
          error={grantError ?? undefined}
          hint="Required, 1 to 500 characters (kept in the internal audit log)."
        />
      </form>
    </Modal>

    <Modal
      open={revokeModalOpen}
      title="Revoke targeted extra slot"
      onClose={() => !revokeSubmitting && setRevokeModalOpen(false)}
      footer={
        <>
          <Button
            variant="secondary"
            onClick={() => setRevokeModalOpen(false)}
            disabled={revokeSubmitting}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            form="detail-revoke-extra-form"
            variant="destructive"
            loading={revokeSubmitting}
          >
            Confirm revoke slot
          </Button>
        </>
      }
    >
      <form
        id="detail-revoke-extra-form"
        className="form-stack"
        onSubmit={handleRevokeExtraSubmit}
        noValidate
      >
        <Alert tone="warning">
          Revoking the extra slot keeps the application of <strong>{registration.applicant.name}</strong> in
          pending review and returns it to general capacity by its original submission time.
        </Alert>
        <TextareaField
          id="detail-revoke-extra-reason"
          label="Reason for revoking extra slot"
          required
          rows={3}
          placeholder="Enter the reason for revoking the extra slot (1 to 500 characters)..."
          value={revokeReason}
          onChange={(e) => {
            setRevokeReason(e.target.value);
            if (revokeError) setRevokeError(null);
          }}
          error={revokeError ?? undefined}
          hint="Required, 1 to 500 characters."
        />
      </form>
    </Modal>
    </>
  );
}
