import { Share2, Trash2 } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { TextInput } from '../../../components/ui/FormFields';
import { Input } from '../../../components/ui/Input';
import { Label } from '../../../components/ui/Label';
import { formatDateRange, formatSessionTimeSlot } from '../../../lib/format';
import { SubmissionResourcesForm } from './SubmissionResourcesForm';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionSchedulePanel({
  controller: c,
  derived: d,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
}) {
  const { submission, eventTimezone, eventStartsAt, eventEndsAt, handleSaveSchedule, sessionStartsAt,
    setSessionStartsAt, sessionEndsAt, setSessionEndsAt, sessionRoom, setSessionRoom, displayOrderStr,
    setDisplayOrderStr, scheduleFieldErrors, savingSchedule, handleClearScheduleSlot,
    savingSlideApproval, handleToggleAdminSlideApproval, handleToggleAdminPublicSlideApproval, markScheduleEdited } = c;
  const {
    canClearSlot,
    speakerOptIn,
    adminSlideApproved,
    speakerAllowPublicSlides,
    adminPublicSlidesApproved,
    hasActiveFile,
    canApproveSlides,
    canTogglePublicSlides,
    isEventPublished,
    isEventPublishedOrCompleted,
    isSelfSubmission,
  } = d;
  if (!submission || submission.status !== 'approved') return null;

  const publicLibraryControls = (
    <div className="mt-4 pt-3 border-t border-border">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-2">
        <span className="text-xs font-semibold text-subtle uppercase">
          Community Resource Library
        </span>
        <Badge tone={speakerAllowPublicSlides ? 'ink' : 'outline'}>
          {speakerAllowPublicSlides
            ? 'Speaker allowed public library'
            : 'Speaker attendee-only'}
        </Badge>
        <Badge tone={adminPublicSlidesApproved ? 'ink' : 'outline'}>
          {adminPublicSlidesApproved
            ? 'Public library approved'
            : 'Public library not approved'}
        </Badge>
      </div>
      <div className="flex items-start gap-2">
        <Input
          type="checkbox"
          id="admin-public-slides-approved"
          className="size-7 min-w-7 shrink-0 p-0"
          checked={adminPublicSlidesApproved}
          disabled={!canTogglePublicSlides}
          onChange={(event) => handleToggleAdminPublicSlideApproval(event.target.checked)}
        />
        <Label htmlFor="admin-public-slides-approved" className="text-sm leading-snug">
          Also allow public post-event download in Community Resource Library
        </Label>
      </div>
      <p className="text-xs text-subtle mt-1 m-0">
        Requires speaker public consent, attendee slide approval, and a completed event before
        public download opens.
      </p>
    </div>
  );

  if (submission.event.status === 'completed') {
    const time = formatSessionTimeSlot(submission.session_starts_at, submission.session_ends_at, true);
    return (
      <Card compact id="schedule">
        <p className="ui-m-0 ui-text-sm wrap-anywhere">
          {time ? (
            <>
              <strong>Scheduled:</strong>{' '}
              {time}{submission.session_room ? `, ${submission.session_room}` : ''}
            </>
          ) : 'Not scheduled'}
        </p>
        {publicLibraryControls}
      </Card>
    );
  }

  return (
    <Card id="schedule">
      <h2 className="section-title">Session schedule &amp; material sharing</h2>
      <p className="text-sm text-subtle m-0">
        Set the time slot and room for the talk in the public event agenda.
        {eventStartsAt && eventEndsAt ? (
          <>
            {' '}
            Event time range: <strong>{formatDateRange(eventStartsAt, eventEndsAt)}</strong>{' '}
            (input time zone: <strong>{eventTimezone}</strong>).
          </>
        ) : (
          <>
            {' '}
            Input time zone: <strong>{eventTimezone}</strong>.
          </>
        )}
      </p>

      <form className="form-stack mt-4" onSubmit={handleSaveSchedule} noValidate>
        <div className="grid-2">
          <TextInput
            id="session-starts-at"
            type="datetime-local"
            step="any"
            label="Session start time"
            disabled={!isEventPublished || savingSchedule}
            value={sessionStartsAt}
            onChange={(e) => {
              setSessionStartsAt(e.target.value);
              markScheduleEdited();
            }}
            error={scheduleFieldErrors.session_starts_at}
          />

          <TextInput
            id="session-ends-at"
            type="datetime-local"
            step="any"
            label="Session end time"
            disabled={!isEventPublished || savingSchedule}
            value={sessionEndsAt}
            onChange={(e) => {
              setSessionEndsAt(e.target.value);
              markScheduleEdited();
            }}
            error={scheduleFieldErrors.session_ends_at}
          />
        </div>

        <div className="grid-2">
          <TextInput
            id="session-room"
            label="Room / stage (optional)"
            maxLength={120}
            placeholder="e.g. Hall A"
            disabled={!isEventPublished || savingSchedule}
            value={sessionRoom}
            onChange={(e) => {
              setSessionRoom(e.target.value);
              markScheduleEdited();
            }}
            error={scheduleFieldErrors.session_room}
          />

          <TextInput
            id="session-display-order"
            type="number"
            min={0}
            max={10000}
            label="Display order"
            disabled={!isEventPublished || savingSchedule}
            value={displayOrderStr}
            onChange={(e) => {
              setDisplayOrderStr(e.target.value);
              markScheduleEdited();
            }}
            error={scheduleFieldErrors.display_order}
            hint="From 0 to 10000 (orders sessions with the same time or no time)."
          />
        </div>

        <div className="flex items-center gap-2 flex-wrap">
          <Button
            type="submit"
            disabled={!isEventPublished || savingSchedule}
            loading={savingSchedule}
          >
            Save session schedule
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={!canClearSlot}
            onClick={handleClearScheduleSlot}
          >
            <Trash2 size={14} aria-hidden="true" />
            Clear time slot
          </Button>
        </div>
      </form>

      <hr className="divider" />

      <div>
        <h3 className="section-title mb-1">Approve slide sharing with attendees</h3>
        <p className="text-sm text-subtle m-0">
          Both the speaker's consent and a review by another admin (not the author) are required to approve the active file
          before confirmed attendees can download it.
        </p>

        <div className="slide-gates-grid mt-3">
          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">
              Speaker's preference
            </span>
            <div>
              <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                {speakerOptIn
                  ? 'Speaker agreed to share slides'
                  : 'Speaker has not enabled slide sharing'}
              </Badge>
            </div>
          </div>

          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">
              Admin approval
            </span>
            <div>
              <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                {adminSlideApproved
                  ? 'File sharing approved'
                  : 'File sharing not approved'}
              </Badge>
            </div>
          </div>
        </div>

        {isSelfSubmission && !adminSlideApproved ? (
          <Alert tone="warning" className="mt-3">
            You authored this proposal, so you cannot approve slide sharing yourself. Ask
            another admin to check the file and approve it.
          </Alert>
        ) : !hasActiveFile && !adminSlideApproved ? (
          <p className="text-xs text-subtle mt-3 m-0">
            An active slide file is required on this proposal before sharing can be approved.
          </p>
        ) : null}

        <div className="mt-4">
          {adminSlideApproved ? (
            <Button
              variant="destructive-outline"
              size="sm"
              disabled={!isEventPublished || savingSlideApproval}
              loading={savingSlideApproval}
              onClick={() => handleToggleAdminSlideApproval(false)}
            >
              Revoke sharing approval
            </Button>
          ) : (
            <Button
              variant="outline"
              size="sm"
              disabled={!canApproveSlides}
              loading={savingSlideApproval}
              onClick={() => handleToggleAdminSlideApproval(true)}
            >
              <Share2 size={14} aria-hidden="true" />
              Approve slide sharing
            </Button>
          )}
        </div>

        {publicLibraryControls}
      </div>

      <hr className="divider" />

      <SubmissionResourcesForm controller={c} canEdit={isEventPublishedOrCompleted} headingLevel="h3" />
    </Card>
  );
}
