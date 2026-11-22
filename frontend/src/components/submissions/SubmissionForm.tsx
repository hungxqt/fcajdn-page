import { useState, type FormEvent } from 'react';
import { useI18n } from '../../i18n/I18nContext';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';
import { TextInput, TextareaField } from '../ui/FormFields';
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
  const { t } = useI18n();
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
      errs.topic_title = t('me.submissions.form.topicTitleError');
    }
    if (topicDescription.trim().length > 5000) {
      errs.topic_description = t('me.submissions.form.topicDescMaxError');
    }
    if (speakerBio.trim().length > 2000) {
      errs.speaker_bio = t('me.submissions.form.speakerBioMaxError');
    }
    if (notesToAdmin.trim().length > 2000) {
      errs.notes_to_admin = t('me.submissions.form.notesMaxError');
    }

    const parsedTags = parseTagsInput(tagsRaw);
    if (parsedTags.error) {
      errs.tags = parsedTags.error;
    }

    let durationNum: number | null = null;
    if (durationStr.trim() !== '') {
      const parsed = Number(durationStr.trim());
      if (!Number.isInteger(parsed) || parsed < 5 || parsed > 480) {
        errs.estimated_duration_minutes = t('me.submissions.form.durationRangeError');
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
        label={t('me.submissions.form.topicTitleLabel')}
        required
        placeholder={t('me.submissions.form.topicTitlePlaceholder')}
        value={topicTitle}
        onChange={(e) => setTopicTitle(e.target.value)}
        error={mergedErrors.topic_title}
        hint={t('me.submissions.form.topicTitleHint')}
      />

      <MarkdownEditorField
        id="topic_description"
        label={t('me.submissions.form.topicDescLabel')}
        placeholder={t('me.submissions.form.topicDescPlaceholder')}
        maxLength={5000}
        value={topicDescription}
        onChange={setTopicDescription}
        error={mergedErrors.topic_description}
        hint={t('me.submissions.form.topicDescHint')}
      />

      <TextareaField
        id="speaker_bio"
        label={t('me.submissions.form.speakerBioLabel')}
        placeholder={t('me.submissions.form.speakerBioPlaceholder')}
        value={speakerBio}
        onChange={(e) => setSpeakerBio(e.target.value)}
        error={mergedErrors.speaker_bio}
        hint={
          defaultBioPrefilled
            ? t('me.submissions.form.speakerBioPrefilledHint')
            : t('me.submissions.form.speakerBioDefaultHint')
        }
      />

      {showSaveAsDefaultBio ? (
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={saveAsDefaultBio}
            disabled={!speakerBio.trim()}
            onChange={(e) => setSaveAsDefaultBio(e.target.checked)}
          />
          <span className="text-sm">
            {t('me.submissions.form.saveDefaultBioLabel')}
          </span>
        </label>
      ) : null}

      <div className="grid-2">
        <TextInput
          id="tags"
          label={t('me.submissions.form.tagsLabel')}
          placeholder={t('me.submissions.form.tagsPlaceholder')}
          value={tagsRaw}
          onChange={(e) => setTagsRaw(e.target.value)}
          error={mergedErrors.tags}
          hint={t('me.submissions.form.tagsHint')}
        />

        <TextInput
          id="estimated_duration_minutes"
          type="number"
          min={5}
          max={480}
          label={t('me.submissions.form.durationLabel')}
          placeholder={t('me.submissions.form.durationPlaceholder')}
          value={durationStr}
          onChange={(e) => setDurationStr(e.target.value)}
          error={mergedErrors.estimated_duration_minutes}
          hint={t('me.submissions.form.durationHint')}
        />
      </div>

      <TextareaField
        id="notes_to_admin"
        label={t('me.submissions.form.notesLabel')}
        placeholder={t('me.submissions.form.notesPlaceholder')}
        value={notesToAdmin}
        onChange={(e) => setNotesToAdmin(e.target.value)}
        error={mergedErrors.notes_to_admin}
        hint={t('me.submissions.form.notesHint')}
      />

      <fieldset className="form-stack card card-compact" aria-describedby="share-slides-help">
        <legend className="font-semibold">{t('me.submissions.form.shareSlidesLegend')}</legend>
        <label className="checkbox-row">
          <input
            type="checkbox"
            id="speaker_share_slides"
            checked={speakerShareSlides}
            disabled={submitting}
            onChange={(e) => setSpeakerShareSlides(e.target.checked)}
          />
          <span>
            {t('me.submissions.form.shareSlidesCheckbox')}
          </span>
        </label>
        <p id="share-slides-help" className="text-xs text-subtle m-0">
          {t('me.submissions.form.shareSlidesHelp')}
        </p>
      </fieldset>

      {fallback ? (
        <fieldset className="form-stack card card-compact" aria-describedby="fallback-help">
          <legend className="font-semibold">{t('me.submissions.form.fallbackLegend')}</legend>
          <label className="checkbox-row">
            <input
              type="checkbox"
              id="attendee_fallback_requested"
              checked={fallbackRequested}
              disabled={fallbackLocked || submitting}
              onChange={(e) => {
                setFallbackRequested(e.target.checked);
                if (!e.target.checked) {
                  setLocalErrors(withoutFallbackError);
                }
              }}
            />
            <span>
              {t('me.submissions.form.fallbackCheckbox')}
            </span>
          </label>
          <p id="fallback-help" className="text-xs text-subtle m-0">
            {fallbackLocked
              ? t('me.submissions.form.fallbackLockedHelp')
              : t('me.submissions.form.fallbackOpenHelp')}
          </p>
          {fallbackRequested ? (
            <TextareaField
              id="attendee_fallback_reason"
              label={t('me.submissions.form.fallbackReasonLabel')}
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
              hint={t('me.submissions.form.fallbackReasonHint', {
                count: countChars(fallbackReason.trim()),
                max: REGISTRATION_REASON_MAX,
              })}
            />
          ) : null}
        </fieldset>
      ) : null}

      <div className="flex items-center justify-end gap-2 mt-2">
        {onCancel ? (
          <Button variant="secondary" onClick={onCancel} disabled={submitting}>
            {t('common.cancel')}
          </Button>
        ) : null}
        <Button type="submit" loading={submitting}>
          {submitLabel}
        </Button>
      </div>
    </form>
  );
}
