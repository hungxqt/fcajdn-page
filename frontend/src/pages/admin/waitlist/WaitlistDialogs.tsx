import { OutboxConfirmDialog } from '../../../components/admin/workbench/OutboxConfirmDialog';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { TextareaField } from '../../../components/ui/FormFields';
import { Modal } from '../../../components/ui/Modal';
import { EXTRA_SLOT_PENDING_NOTICE, PROMOTION_NOTICE } from '../../../lib/format';
import type { WaitlistController } from './useWaitlistPage';

export function WaitlistDialogs({ controller: c }: { controller: WaitlistController; }) {
  const {
    dialog,
    setDialog,
    setDialogError,
    busyId,
    submitDialog,
    dialogText,
    setDialogText,
    dialogError,
    overCapacityPrompt,
    setOverCapacityPrompt,
    executePromoteNext,
    grantTargets,
    setGrantTargets,
    grantSubmitting,
    handleGrantSubmit,
    grantFormError,
    grantReason,
    setGrantReason,
    grantFieldErrors,
    setGrantFieldErrors,
    batchNeedsFifoOverride,
    eventId,
    lifecycle,
    sourceType,
    applicantStatus,
    searchDraft,
    sort,
    grantFifoReason,
    setGrantFifoReason,
  } = c;
  const activeFilterSummary = [
    eventId ? `Event: ${grantTargets?.[0]?.event_title ?? eventId}` : 'All events',
    `Lifecycle: ${lifecycle}`,
    sourceType ? `Source: ${sourceType}` : 'All sources',
    applicantStatus ? `Account: ${applicantStatus}` : 'All accounts',
    searchDraft.trim() ? `Search: ${searchDraft.trim()}` : null,
    `Sort: ${sort}`,
  ].filter(Boolean).join(' · ');
  return (
    <>
      <Modal
        open={dialog !== null}
        title={
          dialog?.kind === 'override'
            ? 'Priority override (skip FIFO)'
            : 'Reject waitlist entry'
        }
        onClose={() => busyId === null && setDialog(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDialog(null)} disabled={busyId !== null}>
              Cancel
            </Button>
            <Button
              type="submit"
              form="waitlist-dialog-form"
              variant={dialog?.kind === 'reject' ? 'destructive' : 'primary'}
              loading={busyId !== null}
            >
              {dialog?.kind === 'override' ? 'Confirm override' : 'Confirm rejection'}
            </Button>
          </>
        }
      >
        <form id="waitlist-dialog-form" className="form-stack" onSubmit={submitDialog} noValidate>
          {dialog?.kind === 'override' ? (
            <Alert tone="warning">
              This person is not first on the waitlist. The reason is saved to the audit log.{' '}
              {PROMOTION_NOTICE}
            </Alert>
          ) : null}
          <TextareaField
            id="waitlist-dialog-text"
            label={dialog?.kind === 'override' ? 'Priority override reason' : 'Rejection reason'}
            required
            rows={3}
            value={dialogText}
            onChange={(e) => {
              setDialogText(e.target.value);
              if (dialogError) setDialogError(null);
            }}
            error={dialogError ?? undefined}
            hint={dialog?.kind === 'override' ? 'From 1 to 500 characters.' : 'From 1 to 1000 characters.'}
          />
        </form>
      </Modal>

      <Modal
        open={overCapacityPrompt !== null}
        title="Confirm promotion beyond open review slots"
        onClose={() => busyId === null && setOverCapacityPrompt(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setOverCapacityPrompt(null)}
              disabled={busyId !== null}
            >
              Cancel
            </Button>
            <Button
              loading={busyId === 'batch'}
              onClick={() =>
                overCapacityPrompt &&
                void executePromoteNext(overCapacityPrompt.requestedCount, true)
              }
            >
              Confirm promotion beyond open slots
            </Button>
          </>
        }
      >
        {overCapacityPrompt ? (
          <div className="form-stack">
            <Alert tone="warning">
              You are asking to move <strong>{overCapacityPrompt.candidatePromoteCount}</strong>{' '}
              applicants to pending review, but the event currently has only{' '}
              <strong>{overCapacityPrompt.openGeneralReviewSlots}</strong> general review slots open
              (<strong>{overCapacityPrompt.overCapacityCount}</strong> more than the open slots
              right now).
            </Alert>
            <p className="text-sm text-muted m-0">
              {overCapacityPrompt.baseCapacity !== null &&
                overCapacityPrompt.generalRegisteredCount !== null ? (
                <>
                  Current general capacity: {overCapacityPrompt.generalRegisteredCount}/
                  {overCapacityPrompt.baseCapacity} confirmed
                  {overCapacityPrompt.eligibleGeneralPendingCount !== null
                    ? ` · ${overCapacityPrompt.eligibleGeneralPendingCount} applications pending review`
                    : ''}
                  .{' '}
                </>
              ) : null}
              {PROMOTION_NOTICE}
            </p>
          </div>
        ) : null}
      </Modal>

      <OutboxConfirmDialog
        open={grantTargets !== null}
        action="allocate targeted extra slots"
        recipientCount={grantTargets?.length ?? 0}
        activeFilter={activeFilterSummary}
        recipients={(grantTargets ?? []).map((target) => target.user.name)}
        preview={EXTRA_SLOT_PENDING_NOTICE}
        error={grantFormError}
        busy={grantSubmitting}
        finalLabel="Confirm extra slot"
        confirmForm="grant-extra-slots-form"
        onClose={() => !grantSubmitting && setGrantTargets(null)}
      >
        <form
          id="grant-extra-slots-form"
          className="form-stack"
          onSubmit={handleGrantSubmit}
          noValidate
        >
          {grantFormError ? <Alert tone="destructive">{grantFormError}</Alert> : null}
          {grantTargets ? (
            <div className="text-xs text-muted">
              <strong>Selected applicants ({grantTargets.length}):</strong>{' '}
              {grantTargets
                .map((t) =>
                  t.fifo_position ? `${t.user.name} (#${t.fifo_position})` : t.user.name,
                )
                .join(', ')}
            </div>
          ) : null}

          <TextareaField
            id="grant-extra-reason"
            label="Reason for allocating extra slot"
            required
            rows={3}
            placeholder="e.g. Extra slot for a representative of the partner club board..."
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantFieldErrors.grant_reason) {
                setGrantFieldErrors((prev) => ({ ...prev, grant_reason: '' }));
              }
            }}
            error={grantFieldErrors.grant_reason || undefined}
            hint="Required, 1 to 500 characters (internal admin audit only, not sent to the applicant)."
          />

          {batchNeedsFifoOverride ? (
            <>
              <Alert tone="warning">
                The current selection skips at least one eligible applicant ahead in the waitlist.
                State the reason for skipping the FIFO order so it can be recorded in the audit log.
              </Alert>
              <TextareaField
                id="grant-fifo-override-reason"
                label="Reason for skipping FIFO order"
                required
                rows={3}
                placeholder="e.g. Priority for a co-organizing partner representative per the cooperation agreement..."
                value={grantFifoReason}
                onChange={(e) => {
                  setGrantFifoReason(e.target.value);
                  if (grantFieldErrors.fifo_override_reason) {
                    setGrantFieldErrors((prev) => ({ ...prev, fifo_override_reason: '' }));
                  }
                }}
                error={grantFieldErrors.fifo_override_reason || undefined}
                hint="Required, 1 to 500 characters when the selection does not start from the top of the waitlist."
              />
            </>
          ) : null}
        </form>
      </OutboxConfirmDialog>
    </>
  );
}
