import { Link } from 'react-router-dom';
import { AlertTriangle, Check, Edit3, X } from 'lucide-react';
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
  const { submission, setRevokeNote, setRevokeNoteError, setRevokeOpen, approveNote, setApproveNote,
    reviewing, handleApprove, changesNote, setChangesNote, changesNoteError, setChangesNoteError,
    handleRequestChanges, rejectNote, setRejectNote, rejectNoteError, setRejectNoteError, handleReject } = c;
  const {
    canShowRevoke,
    isSelfSubmission,
    effective,
    canReview,
    canRequestChanges,
    isPendingOrRevision,
    isEventPublished,
  } = d;
  if (!submission) return null;
  return (
    <>
    {submission.status !== 'pending' ? (
      <Card>
        <h2 className="section-title">Review outcome</h2>
        <div className="text-sm text-muted">
          Status: <strong>{submissionStatusLabel(effective)}</strong>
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
            className="mt-3"
          >
            {submission.review_note}
          </Alert>
        ) : null}
      </Card>
    ) : null}

    {canShowRevoke ? (
      <Card className="danger-zone-card">
        <h2 className="section-title">Revoke talk</h2>
        <p className="text-sm text-muted">
          Emergency action before the event starts: removes the talk from the public event agenda,
          decreases the approved speaker count, and invalidates this session's check-in ticket.
        </p>
        {isSelfSubmission ? (
          <Alert tone="info">
            You authored this proposal, so you cannot revoke it as an admin.
            Open{' '}
            <Link to={`/me/submissions/${submission.id}`} className="link-underline font-medium">
              your speaker profile
            </Link>{' '}
            to withdraw the proposal yourself, or ask another admin to handle it.
          </Alert>
        ) : (
          <Button
            variant="destructive-outline"
            onClick={() => {
              setRevokeNote('');
              setRevokeNoteError(null);
              setRevokeOpen(true);
            }}
          >
            <AlertTriangle size={14} aria-hidden="true" />
            Revoke talk
          </Button>
        )}
      </Card>
    ) : null}

    {isPendingOrRevision && !isEventPublished ? (
      <Card>
        <h2 className="section-title">Review status</h2>
        <div className="text-sm text-muted">
          Effective status: <strong>{submissionStatusLabel(effective)}</strong>
        </div>
        <p className="text-sm text-subtle mt-2 m-0">
          {submission.event.status === 'completed'
            ? 'The event has ended, so approving and rejecting proposals is disabled.'
            : submission.event.status === 'cancelled'
              ? 'The event was canceled, so approving and rejecting proposals is disabled.'
              : 'The event is not published, so proposals cannot be reviewed.'}
        </p>
      </Card>
    ) : isPendingOrRevision && isEventPublished ? (
      <div className={submission.status === 'pending' ? 'grid-3' : 'grid-2'}>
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
          <div className="mt-4">
            <Button
              disabled={!canReview || reviewing !== null}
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
            {submission.attendee_fallback?.intent_status === 'requested' ? (
              <Alert tone="info" className="mb-3">
                The applicant's attendee fallback request is kept while they make
                changes.
              </Alert>
            ) : null}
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
            <div className="mt-4">
              <Button
                variant="outline"
                disabled={!canRequestChanges || reviewing !== null}
                loading={reviewing === 'request_changes'}
                onClick={handleRequestChanges}
              >
                <Edit3 size={15} aria-hidden="true" />
                Request changes
              </Button>
            </div>
          </Card>
        ) : null}

        <Card>
          <h2 className="section-title">Reject proposal</h2>
          <p className="text-sm text-muted">
            Give a clear reason so the applicant understands the review feedback.
          </p>
          {submission.attendee_fallback?.intent_status === 'requested' ? (
            <Alert tone="info" className="mb-3">
              The applicant requested an attendee fallback. If you reject, the system creates an attendance application pending
              review (or adds it to the waitlist if the event is full). That application still needs
              separate approval.
            </Alert>
          ) : null}
          <TextareaField
            id="reject-note"
            label="Rejection reason"
            required
            placeholder="e.g. The topic does not fit the technical focus of this event..."
            value={rejectNote}
            onChange={(e) => {
              setRejectNote(e.target.value);
              if (rejectNoteError) setRejectNoteError(null);
            }}
            error={rejectNoteError ?? undefined}
          />
          <div className="mt-4">
            <Button
              variant="destructive"
              disabled={!canReview || reviewing !== null}
              loading={reviewing === 'reject'}
              onClick={handleReject}
            >
              <X size={15} />
              Reject proposal
            </Button>
          </div>
        </Card>
      </div>
    ) : null}
    </>
  );
}
