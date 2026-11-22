import { useState, type FormEvent } from 'react';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import {
  countChars,
  parseTagsInput,
  REGISTRATION_REASON_MAX,
  validateRegistrationReason,
} from '../../lib/validation';
import type { SubmissionPayload } from '../../types/api';

export interface SubmissionFormInitialValues {
  topic_title: string;
  topic_description: string;
  speaker_bio: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  notes_to_admin: string;
  speaker_share_slides: boolean;
}

/** v1.7 attendee fallback options of the form (D5, D16). */
export interface SubmissionFallbackOptions {
  /** Current stored intent is `requested` (editing keeps it even after registration closes). */
  alreadyRequested: boolean;
  initialReason: string;
  /** `false` when the attendee registration window is known to be closed. */
  registrationOpen?: boolean;
}

function withoutFallbackError(errors: Record<string, string>): Record<string, string> {
  const next = { ...errors };
  delete next.attendee_fallback_reason;
  return next;
}

export function SubmissionForm({
  initialValues,
  submitLabel,
  submitting,
  formError,
  fieldErrors,
  onSubmit,
  onCancel,
  fallback,
  showSaveAsDefaultBio = false,
  defaultBioPrefilled = false,
}: {
  initialValues?: Partial<SubmissionFormInitialValues>;
  submitLabel: string;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onSubmit: (payload: SubmissionPayload) => Promise<void> | void;
  onCancel?: () => void;
  fallback?: SubmissionFallbackOptions;
  showSaveAsDefaultBio?: boolean;
  defaultBioPrefilled?: boolean;
}) {
  const [topicTitle, setTopicTitle] = useState(initialValues?.topic_title ?? '');
  const [topicDescription, setTopicDescription] = useState(initialValues?.topic_description ?? '');
  const [speakerBio, setSpeakerBio] = useState(initialValues?.speaker_bio ?? '');
  const [tagsRaw, setTagsRaw] = useState(initialValues?.tagsRaw ?? '');
  const [saveAsDefaultBio, setSaveAsDefaultBio] = useState(false);
  const [durationStr, setDurationStr] = useState(initialValues?.estimated_duration_minutes ?? '');
  const [notesToAdmin, setNotesToAdmin] = useState(initialValues?.notes_to_admin ?? '');
  const [speakerShareSlides, setSpeakerShareSlides] = useState(
    Boolean(initialValues?.speaker_share_slides),
  );
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});
  // Unchecked by default; checked only when the stored intent is already `requested`.
  const [fallbackRequested, setFallbackRequested] = useState(fallback?.alreadyRequested ?? false);
  const [fallbackReason, setFallbackReason] = useState(fallback?.initialReason ?? '');
  const fallbackLocked =
    Boolean(fallback) && fallback?.registrationOpen === false && !fallback.alreadyRequested;

  const mergedErrors = { ...fieldErrors, ...localErrors };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const errs: Record<string, string> = {};

    const cleanTitle = topicTitle.trim();
    if (cleanTitle.length < 3 || cleanTitle.length > 200) {
      errs.topic_title = 'Topic title must be between 3 and 200 characters.';
    }
    if (topicDescription.trim().length > 5000) {
      errs.topic_description = 'Topic description must be no more than 5,000 characters.';
    }
    if (speakerBio.trim().length > 2000) {
      errs.speaker_bio = 'Speaker bio must be no more than 2,000 characters.';
    }
    if (notesToAdmin.trim().length > 2000) {
      errs.notes_to_admin = 'Notes for the organizers must be no more than 2,000 characters.';
    }

    const parsedTags = parseTagsInput(tagsRaw);
    if (parsedTags.error) {
      errs.tags = parsedTags.error;
    }

    let durationNum: number | null = null;
    if (durationStr.trim() !== '') {
      const parsed = Number(durationStr.trim());
      if (!Number.isInteger(parsed) || parsed < 5 || parsed > 480) {
        errs.estimated_duration_minutes = 'Estimated duration must be a whole number from 5 to 480 minutes.';
      } else {
        durationNum = parsed;
      }
    }

    if (fallback && fallbackRequested) {
      const reasonErr = validateRegistrationReason(fallbackReason);
      if (reasonErr) errs.attendee_fallback_reason = reasonErr;
    }

    setLocalErrors(errs);
    if (Object.keys(errs).length > 0) {
      return;
    }

    await onSubmit({
      topic_title: cleanTitle,
      topic_description: topicDescription.trim() || null,
      speaker_bio: speakerBio.trim() || null,
      tags: parsedTags.tags,
      estimated_duration_minutes: durationNum,
      notes_to_admin: notesToAdmin.trim() || null,
      speaker_share_slides: speakerShareSlides,
      ...(showSaveAsDefaultBio && saveAsDefaultBio && speakerBio.trim()
        ? { save_as_default_bio: true }
        : {}),
      ...(fallback
        ? {
            attendee_fallback_requested: fallbackRequested,
            attendee_fallback_reason: fallbackRequested ? fallbackReason.trim() : null,
          }
        : {}),
    });
  };

  return (
    <form className="form-stack" onSubmit={handleSubmit} noValidate>
      {formError ? <Alert tone="destructive">{formError}</Alert> : null}

      <TextInput
        id="topic_title"
        label="Topic title"
        required
        placeholder="Example: Designing fault-tolerant systems with Rust & Loco"
        value={topicTitle}
        onChange={(e) => setTopicTitle(e.target.value)}
        error={mergedErrors.topic_title}
        hint="At least 3 characters and no more than 200 characters."
      />

      <MarkdownEditorField
        id="topic_description"
        label="Talk description"
        placeholder="Summarize the main points, intended audience, and attendee takeaways..."
        maxLength={5000}
        value={topicDescription}
        onChange={setTopicDescription}
        error={mergedErrors.topic_description}
        hint="Supports basic Markdown (**bold**, *italic*, lists, and https:// links). HTML and embedded images are not supported. Published on the event agenda after approval."
      />

      <TextareaField
        id="speaker_bio"
        label="Speaker bio"
        placeholder="Share your professional experience, current role, or past projects..."
        value={speakerBio}
        onChange={(e) => setSpeakerBio(e.target.value)}
        error={mergedErrors.speaker_bio}
        hint={
          defaultBioPrefilled
            ? 'Pre-filled from your default speaker profile. You can customize it for this event.'
            : 'Published with your talk after approval.'
        }
      />

      {showSaveAsDefaultBio ? (
        <div className="ui-flex ui-items-start ui-gap-3">
          <Input
            type="checkbox"
            id="save_as_default_bio"
            className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary"
            checked={saveAsDefaultBio}
            disabled={!speakerBio.trim() || submitting}
            onChange={(e) => setSaveAsDefaultBio(e.target.checked)}
          />
          <Label htmlFor="save_as_default_bio">
            Save this bio as my default speaker bio for future events
          </Label>
        </div>
      ) : null}

      <div className="grid-2">
        <TextInput
          id="tags"
          label="Topic tags"
          placeholder="rust, architecture, cloud"
          value={tagsRaw}
          onChange={(e) => setTagsRaw(e.target.value)}
          error={mergedErrors.tags}
          hint="Separate tags with commas. Add up to 10 tags, 2–50 characters each."
        />

        <TextInput
          id="estimated_duration_minutes"
          type="number"
          min={5}
          max={480}
          label="Estimated duration (minutes)"
          placeholder="30"
          value={durationStr}
          onChange={(e) => setDurationStr(e.target.value)}
          error={mergedErrors.estimated_duration_minutes}
          hint="From 5 to 480 minutes."
        />
      </div>

      <TextareaField
        id="notes_to_admin"
        label="Private notes for organizers (optional)"
        placeholder="Equipment requests, preferred time slots, or additional contact details..."
        value={notesToAdmin}
        onChange={(e) => setNotesToAdmin(e.target.value)}
        error={mergedErrors.notes_to_admin}
        hint="Internal information visible only to reviewing admins. It will not be published."
      />

      <fieldset className="form-stack card card-compact" aria-describedby="share-slides-help">
        <legend className="font-semibold">Share presentation materials (optional)</legend>
        <div className="flex! items-start! gap-2!">
          <Input
            type="checkbox"
            id="speaker_share_slides"
            className="size-7 min-w-7 shrink-0 p-0"
            checked={speakerShareSlides}
            disabled={submitting}
            onChange={(event) => setSpeakerShareSlides(event.target.checked)}
          />
          <Label htmlFor="speaker_share_slides">
            Share slides with confirmed attendees after the event starts. Admin file approval is
            required.
          </Label>
        </div>
        <p id="share-slides-help" className="text-xs text-subtle m-0">
          Presentation materials are private by default. Confirmed attendees can download the
          active slides only after both the speaker and an admin approve sharing.
        </p>
      </fieldset>

      {fallback ? (
        <fieldset className="form-stack card card-compact" aria-describedby="fallback-help">
          <legend className="font-semibold">Attendee fallback (optional)</legend>
          <div className="flex! items-start! gap-2!">
            <Input
              type="checkbox"
              id="attendee_fallback_requested"
              className="size-7 min-w-7 shrink-0 p-0"
              checked={fallbackRequested}
              disabled={fallbackLocked || submitting}
              onChange={(event) => {
                const requested = event.target.checked;
                setFallbackRequested(requested);
                if (!requested) {
                  setLocalErrors(withoutFallbackError);
                }
              }}
            />
            <Label htmlFor="attendee_fallback_requested">
              If my speaker proposal is rejected, I want to attend this event as an attendee.
            </Label>
          </div>
          <p id="fallback-help" className="text-xs text-subtle m-0">
            {fallbackLocked
              ? 'The registration deadline has passed, so attendee fallback cannot be enabled.'
              : 'This is only a fallback request. It does not create a registration application or hold a place while your speaker proposal is pending review. If your proposal is rejected, the system creates a registration application for admin review, or adds you to the waitlist if the event is full. If your proposal is approved, the fallback is not used.'}
          </p>
          {fallbackRequested ? (
            <TextareaField
              id="attendee_fallback_reason"
              label="Reason for attending (for the fallback registration application)"
              required
              rows={3}
              value={fallbackReason}
              onChange={(e) => {
                setFallbackReason(e.target.value);
                if (localErrors.attendee_fallback_reason) {
                  setLocalErrors(withoutFallbackError);
                }
              }}
              error={mergedErrors.attendee_fallback_reason}
              hint={`${countChars(fallbackReason.trim())}/${REGISTRATION_REASON_MAX} characters (at least 10). Only you and reviewing admins can see this.`}
            />
          ) : null}
        </fieldset>
      ) : null}

      <div className="flex items-center justify-end gap-2 mt-2">
        {onCancel ? (
          <Button variant="secondary" onClick={onCancel} disabled={submitting}>
            Cancel
          </Button>
        ) : null}
        <Button type="submit" loading={submitting}>
          {submitLabel}
        </Button>
      </div>
    </form>
  );
}
