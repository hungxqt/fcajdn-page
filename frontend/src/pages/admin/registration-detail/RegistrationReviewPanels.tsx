import { CheckCircle2, ShieldAlert, UserMinus, XCircle } from 'lucide-react';
import { ModerationConfirmModal } from '../../../components/admin/ModerationConfirmModal';
import { ParticipationRestrictionCard } from '../../../components/admin/ParticipationRestrictionCard';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, registrationStatusLabel } from '../../../lib/format';
import { REVIEW_NOTE_MAX } from '../../../lib/validation';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import { canApproveRegistration, type RegistrationDetailDerived } from './derived';

export function RegistrationReviewPanels({ controller: c, derived: d }: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration } = c;
  if (!registration) return null;

  const isApproveOpen =
    registration.status === 'pending' && registration.event.status === 'published';
  const canApprove = canApproveRegistration(registration, c.nowMs, c.loading || c.submitting !== null);

  return (
    <>
      {registration.status !== 'pending' ? (
        <Card className="ui-flex ui-flex-col ui-gap-3">
          <h2 className="card-subtitle">Moderation &amp; review outcome</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div>
              <strong>Current status:</strong>{' '}
              {registrationStatusLabel(d.effectiveStatus, registration.status)}
            </div>
            {registration.application?.reviewed_from_status ? (
              <div>
                <strong>Decision applied from:</strong>{' '}
                {registrationStatusLabel(
                  registration.application.reviewed_from_status,
                  registration.application.reviewed_from_status,
                )}
              </div>
            ) : null}
            {registration.application?.reviewed_by ? (
              <div>
                <strong>Reviewed by:</strong> {registration.application.reviewed_by.name}
              </div>
            ) : null}
            {registration.application?.reviewed_at ? (
              <div>
                <strong>Reviewed at:</strong>{' '}
                {formatEventDateTime(registration.application.reviewed_at)}
              </div>
            ) : null}
            {registration.application?.review_note ? (
              <div>
                <strong>Decision note:</strong>
                <p className="text-muted mt-1 m-0 pre-wrap-break">
                  {registration.application.review_note}
                </p>
              </div>
            ) : (
              <div className="text-muted">No review note recorded.</div>
            )}
          </div>

          {d.hasPriorApproval && registration.status !== 'registered' ? (
            <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3 text-sm">
              <div className="font-semibold text-text-strong">Preserved prior approval history</div>
              <div className="mt-1 flex flex-col gap-1 text-text-muted">
                {registration.application?.approved_by ? (
                  <div>Approved by: {registration.application.approved_by.name}</div>
                ) : null}
                {registration.application?.approved_at ? (
                  <div>Approved at: {formatEventDateTime(registration.application.approved_at)}</div>
                ) : null}
                {registration.application?.approval_note ? (
                  <div>Approval note: {registration.application.approval_note}</div>
                ) : null}
              </div>
            </div>
          ) : null}

          {registration.status === 'rejected' ? (
            <p className="ui-m-0 text-xs text-text-muted">
              Rejecting permits submitting a fresh application later while registration remains open and within limits (unless a separate revocation restriction is active).
            </p>
          ) : null}
          {registration.status === 'revoked' ? (
            <p className="ui-m-0 text-xs text-text-muted">
              Revoking blocks self-service attendee applications, speaker proposals, and co-speaker invitations for this event across sessions unless explicitly lifted by a Global Admin.
            </p>
          ) : null}
        </Card>
      ) : null}

      <ParticipationRestrictionCard
        eventId={registration.event.id}
        userId={registration.applicant.id}
        userName={registration.applicant.name}
        restriction={registration.active_restriction}
        canLift={d.isGlobalAdmin}
        onLifted={c.handleRestrictionLifted}
      />

      {d.isModeratableStatus ? (
        <div className={isApproveOpen ? 'grid-3' : 'grid-2'}>
          {isApproveOpen ? (
            <Card>
              <div className="flex items-center gap-2 mb-3">
                <CheckCircle2 size={18} />
                <h2 className="card-subtitle-inline">Approve attendance application</h2>
              </div>
              <p className="text-xs text-muted mb-3">
                Approval confirms a seat and queues a confirmation email. Capacity warnings require explicit confirmation.
              </p>
              <div className="flex flex-col gap-3">
                <TextareaField
                  id="approve-review-note"
                  label="Approval note (optional)"
                  rows={4}
                  value={c.approveNote}
                  disabled={!canApprove}
                  error={c.approveNoteError ?? undefined}
                  hint={`Up to ${REVIEW_NOTE_MAX} characters (${d.approveCharCount}/${REVIEW_NOTE_MAX}).`}
                  onChange={(event) => {
                    c.setApproveNote(event.target.value);
                    if (c.approveNoteError) c.setApproveNoteError(null);
                  }}
                />
                {!registration.review.can_approve && d.blockedApproveLabel ? (
                  <p className="text-xs text-muted m-0">{d.blockedApproveLabel}</p>
                ) : null}
                {c.overLimitNotice ? (
                  <Alert tone="warning">{c.overLimitNotice}</Alert>
                ) : null}
                {c.confirmOverLimit ? (
                  <Alert tone="warning" title="Confirm approval above capacity target">
                    The target or venue limit would be exceeded. Capacity is advisory; approve only after checking the warning.
                    <div className="ui-mt-3 flex flex-wrap gap-2">
                      <Button variant="secondary" disabled={c.submitting !== null} onClick={() => c.clearOverLimitConfirmation()}>Cancel</Button>
                      <Button
                        disabled={!canApprove}
                        loading={c.submitting === 'approve'}
                        onClick={() => void c.handleApprove(true)}
                      >
                        Confirm approval
                      </Button>
                    </div>
                  </Alert>
                ) : null}
                <Button
                  variant="primary"
                  disabled={!canApprove || c.confirmOverLimit}
                  loading={c.submitting === 'approve' && !c.confirmOverLimit}
                  onClick={() => void c.handleApprove(false)}
                >
                  Approve application
                </Button>
              </div>
            </Card>
          ) : null}

          <Card className="ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <div className="flex items-center gap-2 mb-3">
                <XCircle size={18} />
                <h2 className="card-subtitle-inline">
                  {d.isPostApproval ? 'Reject approved registration' : 'Reject application'}
                </h2>
              </div>
              <p className="text-xs text-muted mb-3">
                {d.isPostApproval
                  ? 'Cancels this confirmed registration, frees the occupied seat, invalidates the issued ticket & QR code, and emails the rejection reason. The user can re-apply later if eligible.'
                  : 'Declines this pending application and emails the rejection reason. The user may apply again while registration stays open (unless separately restricted).'}
              </p>
              {!registration.review.can_reject && d.blockedRejectLabel ? (
                <Alert tone="info">{d.blockedRejectLabel}</Alert>
              ) : null}
            </div>
            <Button
              variant="destructive-outline"
              disabled={!registration.review.can_reject || c.submitting !== null}
              loading={c.submitting === 'reject'}
              onClick={() => c.openModerationModal('reject')}
            >
              {d.isPostApproval ? 'Reject approved registration' : 'Reject application'}
            </Button>
          </Card>

          <Card className="ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <div className="flex items-center gap-2 mb-3">
                <UserMinus size={18} />
                <h2 className="card-subtitle-inline">
                  {d.isPostApproval ? 'Revoke attendance' : 'Revoke and restrict access'}
                </h2>
              </div>
              <p className="text-xs text-muted mb-3">
                {d.isPostApproval
                  ? 'Revokes attendance, frees one seat, invalidates any issued ticket & QR code, and blocks self-service attendee & speaker applications for this event across sessions until a Global Admin lifts it.'
                  : 'Rejects and permanently blocks this user from self-service attendee registration, speaker proposals, and co-speaker invitations for this event until a Global Admin lifts the restriction.'}
              </p>
              {!registration.review.can_revoke && d.blockedRevokeLabel ? (
                <Alert tone="info">
                  <div className="ui-flex ui-items-start ui-gap-2">
                    <ShieldAlert size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <span>{d.blockedRevokeLabel}</span>
                  </div>
                </Alert>
              ) : null}
            </div>
            <Button
              variant="destructive"
              disabled={!registration.review.can_revoke || c.submitting !== null}
              loading={c.submitting === 'revoke'}
              onClick={() => c.openModerationModal('revoke')}
            >
              {d.isPostApproval ? 'Revoke attendance' : 'Revoke and restrict'}
            </Button>
          </Card>
        </div>
      ) : null}

      <ModerationConfirmModal
        open={c.moderationModal !== null}
        onClose={() => c.closeModerationModal()}
        action={c.moderationModal ?? 'reject'}
        domain="attendee"
        isPostApproval={
          c.moderationSnapshot
            ? c.moderationSnapshot.status === 'registered'
            : d.isPostApproval
        }
        subjectLabel={`${registration.applicant.name} (${registration.applicant.email})`}
        note={c.moderationModal === 'revoke' ? c.revokeNote : c.rejectNote}
        onNoteChange={c.moderationModal === 'revoke' ? c.setRevokeNote : c.setRejectNote}
        error={c.moderationModal === 'revoke' ? c.revokeNoteError : c.rejectNoteError}
        onErrorChange={
          c.moderationModal === 'revoke' ? c.setRevokeNoteError : c.setRejectNoteError
        }
        conflictWarning={c.moderationConflictWarning}
        confirmDisabled={c.moderationConflict}
        busy={c.submitting === 'reject' || c.submitting === 'revoke'}
        onConfirm={(trimmed) => {
          if (c.moderationModal === 'revoke') {
            return c.handleRevoke(trimmed);
          }
          return c.handleReject(trimmed);
        }}
      />
    </>
  );
}
