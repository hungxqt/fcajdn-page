import { CheckCircle2, UserMinus, XCircle } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, registrationStatusLabel } from '../../../lib/format';
import { REVIEW_NOTE_MAX, countChars } from '../../../lib/validation';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationReviewPanels({ controller: c, derived: d }: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration } = c;
  if (!registration) return null;
  if (registration.status !== 'pending') {
    return (
      <>
      <Card>
        <h2 className="card-subtitle">Review outcome</h2>
        <div className="flex flex-col gap-2 text-sm">
          <div><strong>Current status:</strong> {registrationStatusLabel(d.effectiveStatus, registration.status)}</div>
          {registration.application?.reviewed_by ? <div><strong>Reviewer:</strong> {registration.application.reviewed_by.name}</div> : null}
          {registration.application?.reviewed_at ? <div><strong>Reviewed at:</strong> {formatEventDateTime(registration.application.reviewed_at)}</div> : null}
          {registration.application?.review_note ? <div><strong>Review note:</strong><p className="text-muted mt-1 m-0 pre-wrap-break">{registration.application.review_note}</p></div> : <div className="text-muted">No review note.</div>}
        </div>
      </Card>
      {d.canRevoke ? (
        <Card>
          <div className="flex items-center gap-2 mb-3"><UserMinus size={18} /><h2 className="card-subtitle-inline">Revoke attendance</h2></div>
          <p className="text-xs text-muted mb-3">Revoking frees one seat. Nobody is promoted automatically, the attendee is notified, and self-service re-applications are blocked for this event.</p>
          <div className="flex flex-col gap-3">
            <TextareaField
              id="revoke-review-note"
              label="Revocation note"
              required
              rows={4}
              value={c.revokeNote}
              disabled={c.submitting !== null}
              error={c.revokeNoteError ?? undefined}
              hint={`Required, 1-${REVIEW_NOTE_MAX} characters (${countChars(c.revokeNote.trim())}/${REVIEW_NOTE_MAX}).`}
              onChange={(event) => { c.setRevokeNote(event.target.value); if (c.revokeNoteError) c.setRevokeNoteError(null); }}
            />
            <Button variant="destructive" disabled={c.submitting !== null} loading={c.submitting === 'revoke'} onClick={() => void c.handleRevoke()}>Revoke attendance</Button>
          </div>
        </Card>
      ) : null}
      </>
    );
  }
  if (!d.canReviewPendingPublished) return null;
  return (
    <div className="grid-2">
      <Card>
        <div className="flex items-center gap-2 mb-3"><CheckCircle2 size={18} /><h2 className="card-subtitle-inline">Approve attendance application</h2></div>
        <p className="text-xs text-muted mb-3">Approval confirms a seat and queues a confirmation email. Capacity warnings require explicit confirmation.</p>
        <div className="flex flex-col gap-3">
          <TextareaField
            id="approve-review-note"
            label="Approval note (optional)"
            rows={4}
            value={c.approveNote}
            disabled={!registration.review.can_approve || d.isPastOrInactiveEvent || c.submitting !== null}
            error={c.approveNoteError ?? undefined}
            hint={`Up to ${REVIEW_NOTE_MAX} characters (${d.approveCharCount}/${REVIEW_NOTE_MAX}).`}
            onChange={(event) => { c.setApproveNote(event.target.value); if (c.approveNoteError) c.setApproveNoteError(null); }}
          />
          {!registration.review.can_approve && d.blockedLabel ? <p className="text-xs text-muted m-0">{d.blockedLabel}</p> : null}
          {c.confirmOverLimit ? (
            <Alert tone="warning" title="Confirm approval above capacity target">
              The target or venue limit would be exceeded. Capacity is advisory; approve only after checking the warning.
              <div className="ui-mt-3"><Button disabled={c.submitting !== null} loading={c.submitting === 'approve'} onClick={() => void c.handleApprove(true)}>Confirm approval</Button></div>
            </Alert>
          ) : null}
          <Button
            variant="primary"
            disabled={!registration.review.can_approve || d.isPastOrInactiveEvent || c.submitting !== null}
            loading={c.submitting === 'approve' && !c.confirmOverLimit}
            onClick={() => void c.handleApprove(false)}
          >Approve application</Button>
        </div>
      </Card>
      <Card>
        <div className="flex items-center gap-2 mb-3"><XCircle size={18} /><h2 className="card-subtitle-inline">Reject attendance application</h2></div>
        <p className="text-xs text-muted mb-3">The applicant is notified immediately and can apply again while registration is open.</p>
        <div className="flex flex-col gap-3">
          <TextareaField
            id="reject-review-note"
            label="Internal review note"
            required
            rows={4}
            value={c.rejectNote}
            disabled={!registration.review.can_reject || c.submitting !== null}
            error={c.rejectNoteError ?? undefined}
            hint={`Required, 1-${REVIEW_NOTE_MAX} characters (${d.rejectCharCount}/${REVIEW_NOTE_MAX}).`}
            onChange={(event) => { c.setRejectNote(event.target.value); if (c.rejectNoteError) c.setRejectNoteError(null); }}
          />
          <Button variant="destructive" disabled={!registration.review.can_reject || c.submitting !== null} loading={c.submitting === 'reject'} onClick={() => void c.handleReject()}>Reject application</Button>
        </div>
      </Card>
    </div>
  );
}
