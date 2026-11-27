import { Link } from 'react-router-dom';
import { AlertTriangle, Check, Edit3, ShieldAlert, X } from 'lucide-react';
import { ModerationConfirmModal } from '../../../components/admin/ModerationConfirmModal';
import { ParticipationRestrictionCard } from '../../../components/admin/ParticipationRestrictionCard';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, submissionStatusLabel } from '../../../lib/format';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionReviewPanels({
  controller: c,
  derived: d,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
}) {
  const {
    submission, approveNote, setApproveNote, reviewing, revoking, handleApprove,
    changesNote, setChangesNote, changesNoteError, setChangesNoteError, handleRequestChanges,
    rejectNote, setRejectNote, rejectNoteError, setRejectNoteError, handleReject,
    revokeNote, setRevokeNote, revokeNoteError, setRevokeNoteError, handleRevokeSubmission,
    moderationModal, setModerationModal, handleRestrictionLifted,
  } = c;
  const {
    isSelfSubmission,
    effective,
    canApprove,
    canRequestChanges,
    canReject,
    canRevoke,
    blockedApproveLabel,
    blockedRequestChangesLabel,
    blockedRejectLabel,
    blockedRevokeLabel,
    isPendingOrRevision,
    isPostApproval,
    isEventPublished,
    hasPriorApproval,
    isGlobalAdmin,
  } = d;
  if (!submission) return null;

  const rejectBlock = submission.review?.reject_blocked_reason;
  const revokeBlock = submission.review?.revoke_blocked_reason;
  const eventStarted = rejectBlock === 'started' && revokeBlock === 'started';
  const eventEnded = submission.event.status === 'completed' &&
    rejectBlock === 'event_not_open' && revokeBlock === 'event_not_open';
  const timeLocked = !canReject && !canRevoke && (eventStarted || eventEnded);

  return (
    <>
      {submission.status !== 'pending' || submission.review_note ? (
        <Card className="ui-flex ui-flex-col ui-gap-3">
          <h2 className="section-title">Moderation &amp; review outcome</h2>
          <div className="text-sm text-muted">
            Status: <strong>{submissionStatusLabel(effective)}</strong>
            {submission.reviewed_from_status
              ? ` · Applied from ${submissionStatusLabel(submission.reviewed_from_status)}`
              : ''}
            {submission.reviewed_by ? ` · Handled by ${submission.reviewed_by.name}` : ''}
            {submission.reviewed_at
              ? ` at ${formatEventDateTime(submission.reviewed_at)}`
              : ''}
          </div>
          {submission.review_note ? (
            <Alert
              tone={
                submission.status === 'rejected' || submission.status === 'revoked'
                  ? 'destructive'
                  : submission.status === 'revision_requested'
                    ? 'warning'
                    : 'info'
              }
            >
              {submission.review_note}
            </Alert>
          ) : null}

          {hasPriorApproval && submission.status !== 'approved' ? (
            <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3 text-sm">
              <div className="font-semibold text-text-strong">Preserved prior approval history</div>
              <div className="mt-1 flex flex-col gap-1 text-text-muted">
                {submission.approved_by ? <div>Approved by: {submission.approved_by.name}</div> : null}
                {submission.approved_at ? (
                  <div>Approved at: {formatEventDateTime(submission.approved_at)}</div>
                ) : null}
                {submission.approval_note ? <div>Approval note: {submission.approval_note}</div> : null}
              </div>
            </div>
          ) : null}

          {submission.status === 'rejected' ? (
            <p className="ui-m-0 text-xs text-text-muted">
              Rejecting allows submitting a new speaker proposal later while proposals stay open (unless a self-service restriction is active).
            </p>
          ) : null}
          {submission.status === 'revoked' ? (
            <p className="ui-m-0 text-xs text-text-muted">
              Revoking blocks self-service speaker proposals, attendee applications, and co-speaker invitations for this event across sessions until a Global Admin lifts the restriction.
            </p>
          ) : null}
        </Card>
      ) : null}

      <ParticipationRestrictionCard
        eventId={submission.event.id}
        userId={submission.applicant.id}
        userName={submission.applicant.name}
        restriction={submission.active_restriction}
        canLift={isGlobalAdmin}
        onLifted={handleRestrictionLifted}
      />

      {isPendingOrRevision && !isEventPublished ? (
        <Card>
          <h2 className="section-title">Review status</h2>
          <div className="text-sm text-muted">
            Effective status: <strong>{submissionStatusLabel(effective)}</strong>
          </div>
          <p className="text-sm text-subtle mt-2 m-0">
            {submission.event.status === 'completed'
              ? 'The event has ended, so approving, rejecting, and revoking proposals is disabled.'
              : submission.event.status === 'cancelled'
                ? 'The event was canceled, so approving, rejecting, and revoking proposals is disabled.'
                : 'The event is not published, so proposals cannot be reviewed.'}
          </p>
        </Card>
      ) : null}

      {isPendingOrRevision && isEventPublished ? (
        <div className={submission.status === 'pending' ? 'grid-2' : 'grid-2'}>
          <Card>
            <h2 className="section-title">Approve proposal</h2>
            <p className="text-sm text-muted">
              When approved, the topic and speaker appear in the public event agenda.
            </p>
            <TextareaField
              id="approve-note"
              label="Approval note (optional)"
              placeholder="A message or preparation guidance for the speaker..."
              value={approveNote}
              onChange={(e) => setApproveNote(e.target.value)}
            />
            {!canApprove && blockedApproveLabel ? (
              <p className="mt-2 text-xs text-text-muted">{blockedApproveLabel}</p>
            ) : null}
            <div className="mt-4">
              <Button
                disabled={!canApprove || reviewing !== null || revoking}
                loading={reviewing === 'approve'}
                onClick={handleApprove}
              >
                <Check size={15} />
                Approve speaker
              </Button>
            </div>
          </Card>

          {submission.status === 'pending' ? (
            <Card>
              <h2 className="section-title">Request changes</h2>
              <p className="text-sm text-muted">
                Move the proposal to <strong>Changes requested</strong> so the applicant can update the content
                or slides and resubmit for review before the event starts.
              </p>
              <TextareaField
                id="request-changes-note"
                label="Requested changes"
                required
                placeholder="e.g. Add learning objectives and update the slides that show the architecture..."
                value={changesNote}
                onChange={(e) => {
                  setChangesNote(e.target.value);
                  if (changesNoteError) setChangesNoteError(null);
                }}
                error={changesNoteError ?? undefined}
              />
              {!canRequestChanges && blockedRequestChangesLabel ? (
                <p className="mt-2 text-xs text-text-muted">{blockedRequestChangesLabel}</p>
              ) : null}
              <div className="mt-4">
                <Button
                  variant="outline"
                  disabled={!canRequestChanges || reviewing !== null || revoking}
                  loading={reviewing === 'request_changes'}
                  onClick={handleRequestChanges}
                >
                  <Edit3 size={15} aria-hidden="true" />
                  Request changes
                </Button>
              </div>
            </Card>
          ) : null}

          <Card className="ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <h2 className="section-title">Reject proposal</h2>
              <p className="text-sm text-muted">
                Declines this proposal and sends feedback. The user may submit a new proposal while proposals remain open (unless restricted).
              </p>
              {!canReject && blockedRejectLabel ? (
                <Alert tone="info" className="mt-2">{blockedRejectLabel}</Alert>
              ) : null}
            </div>
            <div>
              <Button
                variant="destructive-outline"
                disabled={!canReject || reviewing !== null || revoking}
                loading={reviewing === 'reject'}
                onClick={() => {
                  setRejectNote('');
                  setRejectNoteError(null);
                  setModerationModal('reject');
                }}
              >
                <X size={15} />
                Reject proposal
              </Button>
            </div>
          </Card>

          <Card className="ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <h2 className="section-title">Revoke speaker participation</h2>
              <p className="text-sm text-muted">
                Declines the proposal and blocks all self-service attendee &amp; speaker submissions by this user on this event across sessions until a Global Admin lifts the restriction.
              </p>
              {!canRevoke && blockedRevokeLabel ? (
                <Alert tone="info" className="mt-2">{blockedRevokeLabel}</Alert>
              ) : null}
            </div>
            <div>
              <Button
                variant="destructive"
                disabled={!canRevoke || reviewing !== null || revoking}
                loading={revoking}
                onClick={() => {
                  setRevokeNote('');
                  setRevokeNoteError(null);
                  setModerationModal('revoke');
                }}
              >
                <AlertTriangle size={14} aria-hidden="true" />
                Revoke talk
              </Button>
            </div>
          </Card>
        </div>
      ) : null}

      {isPostApproval && timeLocked ? (
        <p className="ui-m-0 text-sm text-text-muted">
          {eventEnded ? 'The event has ended.' : 'The event has started.'} Reject and revoke are locked.
        </p>
      ) : isPostApproval ? (
        <div className="grid-2">
          <Card className="ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <h2 className="section-title">Reject approved proposal</h2>
              <p className="text-sm text-muted">
                Cancels approval, removes the talk from the agenda, frees the speaker slot, invalidates the speaker ticket &amp; QR code, and notifies the speaker. Re-submission remains allowed unless restricted.
              </p>
              {!canReject && blockedRejectLabel ? (
                <Alert tone="info" className="mt-2">{blockedRejectLabel}</Alert>
              ) : null}
            </div>
            <div>
              <Button
                variant="destructive-outline"
                disabled={!canReject || reviewing !== null || revoking}
                loading={reviewing === 'reject'}
                onClick={() => {
                  setRejectNote('');
                  setRejectNoteError(null);
                  setModerationModal('reject');
                }}
              >
                <X size={15} aria-hidden="true" />
                Reject approved proposal
              </Button>
            </div>
          </Card>

          <Card className="danger-zone-card ui-flex ui-flex-col ui-justify-between ui-gap-4">
            <div>
              <h2 className="section-title">Revoke talk</h2>
              <p className="text-sm text-muted">
                Removes the talk from the public event agenda, frees the speaker slot, invalidates the speaker ticket &amp; QR code, and blocks self-service registration and speaker submissions for this event across sessions.
              </p>
              {isSelfSubmission ? (
                <Alert tone="info">
                  You authored this proposal, so you cannot revoke it as an admin. Open{' '}
                  <Link to={`/me/submissions/${submission.id}`} className="link-underline font-medium">
                    your speaker profile
                  </Link>{' '}
                  to withdraw the proposal yourself, or ask another admin to handle it.
                </Alert>
              ) : !canRevoke && blockedRevokeLabel ? (
                <Alert tone="info" className="mt-2">
                  <div className="ui-flex ui-items-start ui-gap-2">
                    <ShieldAlert size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <span>{blockedRevokeLabel}</span>
                  </div>
                </Alert>
              ) : null}
            </div>
            {!isSelfSubmission ? (
              <div>
                <Button
                  variant="destructive"
                  disabled={!canRevoke || reviewing !== null || revoking}
                  loading={revoking}
                  onClick={() => {
                    setRevokeNote('');
                    setRevokeNoteError(null);
                    setModerationModal('revoke');
                  }}
                >
                  <AlertTriangle size={14} aria-hidden="true" />
                  Revoke talk
                </Button>
              </div>
            ) : null}
          </Card>
        </div>
      ) : null}

      <ModerationConfirmModal
        open={moderationModal !== null}
        onClose={() => setModerationModal(null)}
        action={moderationModal ?? 'reject'}
        domain="speaker"
        isPostApproval={isPostApproval}
        subjectLabel={`${submission.topic_title} (${submission.applicant.name})`}
        note={moderationModal === 'revoke' ? revokeNote : rejectNote}
        onNoteChange={moderationModal === 'revoke' ? setRevokeNote : setRejectNote}
        error={moderationModal === 'revoke' ? revokeNoteError : rejectNoteError}
        onErrorChange={
          moderationModal === 'revoke' ? setRevokeNoteError : setRejectNoteError
        }
        busy={reviewing === 'reject' || revoking}
        onConfirm={(trimmed) => {
          if (moderationModal === 'revoke') {
            return handleRevokeSubmission(trimmed);
          }
          return handleReject(trimmed);
        }}
      />
    </>
  );
}
