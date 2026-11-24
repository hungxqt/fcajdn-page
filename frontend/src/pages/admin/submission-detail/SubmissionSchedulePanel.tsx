import { Lock, Share2, Trash2 } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { TextInput } from '../../../components/ui/FormFields';
import { formatDateRange } from '../../../lib/format';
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
    savingSlideApproval, handleToggleAdminSlideApproval, markScheduleEdited,
    recordingUrl, setRecordingUrl, repoUrl, setRepoUrl, resourcesLocked, setResourcesLocked,
    resourceFieldErrors, savingResources, handleSaveResources } = c;
  const {
    canClearSlot,
    speakerOptIn,
    adminSlideApproved,
    hasActiveFile,
    canApproveSlides,
    isEventPublished,
    isEventPublishedOrCompleted,
    isSelfSubmission,
  } = d;
  if (!submission) return null;
  return (
    <>
    {submission.status === 'approved' ? (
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
        </div>

        <hr className="divider" />

        <div>
          <h3 className="section-title mb-1">Talk recording &amp; repository links</h3>
          <p className="text-sm text-subtle m-0">
            Organizers can add, curate, or lock verified https:// recording and companion code
            links even after the event is marked completed.
          </p>

          <form className="form-stack mt-4" onSubmit={handleSaveResources} noValidate>
            <div className="grid-2">
              <TextInput
                id="admin-talk-recording-url"
                type="url"
                label="Recording URL (optional)"
                maxLength={2048}
                placeholder="https://video.example.org/..."
                disabled={!isEventPublishedOrCompleted || savingResources}
                value={recordingUrl}
                onChange={(e) => setRecordingUrl(e.target.value)}
                error={resourceFieldErrors.recording_url}
              />

              <TextInput
                id="admin-talk-repo-url"
                type="url"
                label="Repository / companion URL (optional)"
                maxLength={2048}
                placeholder="https://github.com/..."
                disabled={!isEventPublishedOrCompleted || savingResources}
                value={repoUrl}
                onChange={(e) => setRepoUrl(e.target.value)}
                error={resourceFieldErrors.repo_url}
              />
            </div>

            <label className="ui-flex items-center gap-2 text-sm text-text-default cursor-pointer select-none">
              <input
                type="checkbox"
                checked={resourcesLocked}
                disabled={!isEventPublishedOrCompleted || savingResources}
                onChange={(e) => setResourcesLocked(e.target.checked)}
              />
              <Lock size={14} aria-hidden="true" />
              <span>Lock speaker from editing recording &amp; repository links</span>
            </label>

            <div>
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={!isEventPublishedOrCompleted || savingResources}
                loading={savingResources}
              >
                Save talk resources
              </Button>
            </div>
          </form>
        </div>
      </Card>
    ) : null}
    </>
  );
}
