import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Copy, Save } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { TextareaField, TextInput } from '../ui/FormFields';
import { parseTagsInput } from '../../lib/validation';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import {
  clearRegistrationDraft, loadRegistrationDraft, saveRegistrationDraft, type RegistrationDraft,
} from '../../lib/registrationDraft';
import type { IntakeAnswerInput, IntakeQuestionView, SubmissionPayload } from '../../types/api';
import { ProfileIncompleteNotice } from './ProfileIncompleteNotice';
import { RegistrationApplicationFields } from './RegistrationApplicationFields';
import { orderRegistrationQuestions, registrationFieldId, validateRegistrationApplication } from './registrationApplicationForm';

export type SpeakerProposalPayload = SubmissionPayload & { attendee_answers?: IntakeAnswerInput[] };
export type SpeakerProposalRejection = {
  submitted: false;
  attendeeReview?: { field?: string; questions?: IntakeQuestionView[] };
};
export type SpeakerProposalResult = { submitted: true } | SpeakerProposalRejection;

const ATTENDEE_PREFIX = 'speaker-attendee';
const EMPTY_ATTENDEE_DRAFT: RegistrationDraft = { reason: '', answers: {} };

interface DraftState {
  topic_title: string;
  topic_description: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  speaker_bio: string;
  speaker_share_slides: boolean;
  apply_as_attendee: boolean;
  saveAsDefaultBio: boolean;
  step: number;
  notes_to_admin: string;
}

const EMPTY_DRAFT: DraftState = {
  topic_title: '', topic_description: '', tagsRaw: '', estimated_duration_minutes: '',
  speaker_bio: '', speaker_share_slides: false, apply_as_attendee: false, notes_to_admin: '',
  saveAsDefaultBio: false, step: 1,
};

function formatDeadline(value: string | null): string {
  if (!value) return 'when the event starts';
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'Asia/Ho_Chi_Minh', day: '2-digit', month: '2-digit', year: 'numeric',
    hour: '2-digit', minute: '2-digit', hour12: false,
  }).format(new Date(value));
}

function validateTalk(draft: DraftState, tagsError?: string | null) {
  const errors: Record<string, string> = {};
  const title = draft.topic_title.trim();
  if (title.length < 3 || title.length > 200) errors.topic_title = 'Topic title must be between 3 and 200 characters.';
  if (draft.topic_description.trim().length > 5000) errors.topic_description = 'Topic description must be no more than 5,000 characters.';
  if (tagsError) errors.tagsRaw = tagsError;
  const duration = Number(draft.estimated_duration_minutes);
  if (draft.estimated_duration_minutes && (!Number.isInteger(duration) || duration < 5 || duration > 480)) errors.estimated_duration_minutes = 'Duration must be between 5 and 480 minutes.';
  return errors;
}

function validateSpeakerProfile(bio: string): Record<string, string> {
  return bio.trim().length > 2000 ? { speaker_bio: 'Speaker bio must be no more than 2,000 characters.' } : {};
}

function focusField(field: string) {
  const id = field.startsWith('attendee_') ? registrationFieldId(ATTENDEE_PREFIX, field.slice('attendee_'.length)) : field;
  const control = document.getElementById(id);
  control?.focus();
  return document.activeElement === control;
}

function displayAnswer(value: IntakeAnswerInput['value']) {
  if (Array.isArray(value)) return value.join(', ');
  if (typeof value === 'boolean') return value ? 'Yes' : 'No';
  return value;
}

export function SpeakerWizardStepper({
  eventId,
  userId,
  defaultSpeakerBio = '',
  initialTopicTitle = '',
  showSaveAsDefaultBio = false,
  deadline,
  windowOpen,
  registrationOpen,
  questions = [],
  attendeeStatus,
  missingProfileItems,
  onUpdateProfile,
  submitting,
  formError,
  fieldErrors,
  onReloadQuestions,
  onSubmit,
  onCancel,
}: {
  eventId: string;
  userId: string;
  defaultSpeakerBio?: string | null;
  initialTopicTitle?: string;
  showSaveAsDefaultBio?: boolean;
  deadline: string | null;
  windowOpen: boolean;
  registrationOpen: boolean;
  questions?: IntakeQuestionView[];
  attendeeStatus?: string;
  missingProfileItems: string[] | null;
  onUpdateProfile: () => void;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onReloadQuestions?: () => Promise<SpeakerProposalRejection>;
  onSubmit: (payload: SpeakerProposalPayload) => Promise<SpeakerProposalResult>;
  onCancel: () => void;
}) {
  const storageKey = `fcaj:speaker-draft:${eventId}:${userId}`;
  const defaultBioClean = defaultSpeakerBio ?? '';
  const attendeeDraftKey = `${eventId}:speaker`;
  const [attendeeDraft, setAttendeeDraft] = useState(() => loadRegistrationDraft(userId, attendeeDraftKey) ?? EMPTY_ATTENDEE_DRAFT);
  const [draft, setDraft] = useState<DraftState>(() => {
    try {
      const stored = localStorage.getItem(storageKey);
      if (stored) {
        const parsed = JSON.parse(stored) as Partial<DraftState>;
        return {
          ...EMPTY_DRAFT,
          ...parsed,
          step: parsed.step ?? 2,
          topic_title: parsed.topic_title ?? initialTopicTitle,
          speaker_bio: parsed.speaker_bio ?? defaultBioClean,
        };
      }
      return { ...EMPTY_DRAFT, topic_title: initialTopicTitle, speaker_bio: defaultBioClean };
    } catch {
      return { ...EMPTY_DRAFT, topic_title: initialTopicTitle, speaker_bio: defaultBioClean };
    }
  });
  const orderedQuestions = useMemo(() => orderRegistrationQuestions(questions), [questions]);
  const parsedTags = useMemo(() => parseTagsInput(draft.tagsRaw), [draft.tagsRaw]);
  const attendeeRegistrationClosed = draft.apply_as_attendee && !registrationOpen && !attendeeStatus;
  const applyAsAttendee = draft.apply_as_attendee && registrationOpen && !attendeeStatus;
  const attendee = applyAsAttendee ? validateRegistrationApplication(attendeeDraft, orderedQuestions) : null;
  const [step, setStep] = useState(() => {
    if (draft.step < 2 || Object.keys(validateTalk(draft, parsedTags.error)).length) return 1;
    if (attendeeRegistrationClosed || draft.step < 3 || Object.keys(validateSpeakerProfile(draft.speaker_bio)).length || Object.keys(attendee?.errors ?? {}).length) return 2;
    return 3;
  });
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});
  const [pendingFocus, setPendingFocus] = useState<{ target: string; id: number } | null>(null);
  const handledFocusIdRef = useRef(0);
  const [reloadingQuestions, setReloadingQuestions] = useState(false);
  const [saveStatus, setSaveStatus] = useState('');
  const [saveFailed, setSaveFailed] = useState(false);
  const [consent, setConsent] = useState(false);
  const [attemptedSubmit, setAttemptedSubmit] = useState(false);
  const isClosed = !windowOpen;
  const submitDisabled = isClosed || missingProfileItems !== null;
  const hasUnsavedDraft =
    !isClosed &&
    Boolean(
      draft.topic_title.trim() ||
        draft.topic_description.trim() ||
        draft.tagsRaw.trim() ||
        draft.estimated_duration_minutes ||
        draft.speaker_bio !== defaultBioClean ||
        draft.speaker_share_slides ||
        draft.apply_as_attendee ||
        draft.notes_to_admin.trim() ||
        attendeeDraft.reason.trim() ||
        Object.keys(attendeeDraft.answers).length ||
        draft.saveAsDefaultBio ||
        consent,
    );
  const { dialog: unsavedDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    hasUnsavedDraft && !submitting,
  );

  const clearError = (key: string) => {
    setLocalErrors((current) => {
      if (!current[key]) return current;
      const next = { ...current };
      delete next[key];
      return next;
    });
  };

  const update = <K extends keyof DraftState>(key: K, value: DraftState[K]) => {
    setDraft((current) => ({ ...current, [key]: value }));
    clearError(key);
  };

  const saveDraft = useCallback(() => {
    saveRegistrationDraft(userId, attendeeDraftKey, attendeeDraft);
    // The shared helper is best-effort. Confirm what this tab can recover before allowing a profile redirect.
    const expectedAttendee = attendeeDraft.reason.trim() || Object.keys(attendeeDraft.answers).length
      ? attendeeDraft : null;
    const attendeeSaved = JSON.stringify(loadRegistrationDraft(userId, attendeeDraftKey)) === JSON.stringify(expectedAttendee);
    let speakerSaved = false;
    try {
      localStorage.setItem(storageKey, JSON.stringify(draft));
      speakerSaved = true;
    } catch {
      // The attendee draft can still be saved in session storage.
    }
    if (speakerSaved && attendeeSaved) {
      const time = new Intl.DateTimeFormat('en-US', {
        timeZone: 'Asia/Ho_Chi_Minh', hour: '2-digit', minute: '2-digit', hour12: false,
      }).format(new Date());
      setSaveStatus(`Draft saved at ${time} GMT+7`);
      setSaveFailed(false);
      return true;
    }
    setSaveStatus('Could not save the whole draft on this device. Copy your draft before leaving this page.');
    setSaveFailed(true);
    return false;
  }, [attendeeDraft, attendeeDraftKey, draft, storageKey, userId]);

  useEffect(() => {
    if (submitting) return;
    const timer = window.setTimeout(saveDraft, 150);
    return () => window.clearTimeout(timer);
  }, [saveDraft, submitting]);

  useEffect(() => {
    if (!pendingFocus || step !== 2 || handledFocusIdRef.current === pendingFocus.id) return;
    handledFocusIdRef.current = pendingFocus.id;
    if (!focusField(pendingFocus.target)) focusField('speaker-step-heading');
  }, [pendingFocus, step]);

  const visitProfile = () => {
    if (saveDraft()) bypassNextNavigation();
    onUpdateProfile();
  };

  const profileErrors = () => ({
    ...validateSpeakerProfile(draft.speaker_bio),
    ...Object.fromEntries(Object.entries(attendee?.errors ?? {}).map(([field, value]) => [`attendee_${field}`, value])),
  });

  const continueStep = () => {
    const errors = step === 1 ? validateTalk(draft, parsedTags.error) : profileErrors();
    setLocalErrors(errors);
    const first = Object.keys(errors)[0];
    if (first) {
      focusField(first);
      return;
    }
    const next = step + 1;
    setConsent(false);
    setStep(next);
    setDraft((current) => ({
      ...current,
      step: Math.max(current.step, next),
      apply_as_attendee: step === 2 && attendeeRegistrationClosed ? false : current.apply_as_attendee,
    }));
    window.scrollTo({ top: 0, behavior: 'smooth' });
  };

  const reviewAttendeeFields = ({ attendeeReview }: SpeakerProposalRejection) => {
    if (!attendeeReview) return;
    let target = attendeeReview.field ?? 'speaker-step-heading';
    if (attendeeReview.questions) {
      const validation = validateRegistrationApplication(attendeeDraft, orderRegistrationQuestions(attendeeReview.questions));
      const first = Object.keys(validation.errors)[0];
      if (first) target = `attendee_${first}`;
      setLocalErrors(Object.fromEntries(Object.entries(validation.errors).map(([key, message]) => [`attendee_${key}`, message])));
    }
    setConsent(false);
    setStep(2);
    setPendingFocus((current) => ({ target, id: (current?.id ?? 0) + 1 }));
  };

  const retryIntake = async () => {
    if (!onReloadQuestions) return;
    setReloadingQuestions(true);
    try {
      reviewAttendeeFields(await onReloadQuestions());
    } finally {
      setReloadingQuestions(false);
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (step !== 3 || submitDisabled || submitting || attendeeRegistrationClosed) return;
    setAttemptedSubmit(true);
    const talk = validateTalk(draft, parsedTags.error);
    const profile = profileErrors();
    const review: Record<string, string> = {};
    if (draft.notes_to_admin.trim().length > 2000) review.notes_to_admin = 'Notes must be no more than 2,000 characters.';
    if (!consent) review.consent = 'Confirm the information before submitting your proposal.';
    const errors = { ...talk, ...profile, ...review };
    setLocalErrors(errors);
    const first = Object.keys(errors)[0];
    if (first) {
      setStep(Object.keys(talk).length ? 1 : Object.keys(profile).length ? 2 : 3);
      window.setTimeout(() => focusField(first));
      return;
    }
    bypassNextNavigation();
    const result = await onSubmit({
      topic_title: draft.topic_title.trim(),
      topic_description: draft.topic_description.trim() || null,
      tags: parsedTags.tags,
      estimated_duration_minutes: draft.estimated_duration_minutes ? Number(draft.estimated_duration_minutes) : null,
      speaker_bio: draft.speaker_bio.trim() || null,
      speaker_share_slides: draft.speaker_share_slides,
      ...(showSaveAsDefaultBio && draft.saveAsDefaultBio && draft.speaker_bio.trim()
        ? { save_as_default_bio: true }
        : {}),
      apply_as_attendee: applyAsAttendee,
      ...(attendee ? { attendee_reason: attendee.reason, attendee_answers: attendee.answers } : {}),
      notes_to_admin: draft.notes_to_admin.trim() || null,
    });
    if (result.submitted) {
      try { localStorage.removeItem(storageKey); } catch { /* Storage may be unavailable. */ }
      clearRegistrationDraft(userId, attendeeDraftKey);
    } else {
      reviewAttendeeFields(result);
    }
  };

  const copyDraft = async () => {
    const answers = Object.entries(attendeeDraft.answers).map(([id, value]) => {
      const label = orderedQuestions.find((question) => question.id === id)?.label ?? `Question ${id}`;
      return `${label}: ${displayAnswer(value)}`;
    });
    const text = [
      `Topic: ${draft.topic_title}`,
      `Description: ${draft.topic_description}`,
      `Tags: ${draft.tagsRaw}`,
      `Estimated duration (minutes): ${draft.estimated_duration_minutes}`,
      `Speaker bio: ${draft.speaker_bio}`,
      `Share slides: ${displayAnswer(draft.speaker_share_slides)}`,
      `Save as default bio: ${displayAnswer(draft.saveAsDefaultBio)}`,
      `Notes to organizers: ${draft.notes_to_admin}`,
      `Also apply to attend: ${displayAnswer(draft.apply_as_attendee)}`,
      `Reason for attending: ${attendeeDraft.reason}`,
      ...answers,
    ].join('\n\n');
    try { await navigator.clipboard.writeText(text); setSaveStatus('Draft copied.'); } catch { setSaveStatus('Could not copy automatically. Select and copy the form content.'); }
  };

  const errors = { ...fieldErrors, ...localErrors };
  const attendeeFieldErrors = {
    reason: errors.attendee_reason,
    ...Object.fromEntries(orderedQuestions.map(({ id }) => [
      `answers.${id}`, errors[`attendee_answers.${id}`],
    ])),
  };
  const existingAttendee = attendeeStatus ? (
    <p className="ui-m-0 text-sm text-text-muted">
      Attendee application status: {attendeeStatus}.{' '}
      <Link className="underline underline-offset-4" to={`/me/events/${encodeURIComponent(eventId)}`}>View my application</Link>
    </p>
  ) : null;
  return (
    <form className="ui-flex ui-flex-col ui-gap-6" onSubmit={submit} noValidate>
      {missingProfileItems !== null ? (
        <ProfileIncompleteNotice actionLabel="submitting a talk" missingItems={missingProfileItems} onUpdateProfile={visitProfile} />
      ) : null}
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 border-b border-border-hairline pb-5">
        <div>
          <p className="ui-m-0 font-mono text-sm font-medium tabular-nums">Step {step}/3</p>
          <h2 id="speaker-step-heading" tabIndex={-1} className="ui-mt-2 ui-m-0 text-lg font-semibold text-text-strong">
            {step === 1 ? 'Talk content' : step === 2 ? 'Speaker profile' : 'Confirm'}
          </h2>
        </div>
        <Button variant="outline" size="sm" onClick={saveDraft}><Save className="size-ext-16" aria-hidden="true" />Save draft</Button>
      </div>

      <p className="ui-m-0 font-mono text-sm tabular-nums text-text-muted">
        {deadline ? `Proposals accepted until ${formatDeadline(deadline)} GMT+7` : 'Proposals accepted until the event starts.'}
      </p>
      {isClosed ? <Alert tone="destructive">The call for proposals is closed. You can still read and copy your draft.</Alert> : null}
      {attendeeRegistrationClosed ? (
        <Alert tone="warning">Attendee registration has closed. You can still submit your speaker proposal.</Alert>
      ) : null}
      {formError ? (
        <Alert
          tone="destructive"
          action={onReloadQuestions ? (
            <Button variant="outline" size="sm" loading={reloadingQuestions} onClick={() => void retryIntake()}>
              Reload registration questions
            </Button>
          ) : undefined}
        >{formError}</Alert>
      ) : null}
      <p className={`ui-m-0 text-sm ${saveFailed ? 'text-status-error-text' : 'text-text-muted'}`} role="status" aria-live="polite">{saveStatus}</p>
      {saveFailed || attendeeRegistrationClosed ? <Button variant="outline" size="sm" className="self-start" onClick={() => void copyDraft()}><Copy className="size-ext-16" aria-hidden="true" />Copy draft</Button> : null}

      {step === 1 ? (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <TextInput id="topic_title" label="Topic title" required value={draft.topic_title} onBlur={() => setLocalErrors(validateTalk(draft, parsedTags.error))} onChange={(event) => update('topic_title', event.target.value)} error={errors.topic_title} />
          <TextareaField id="topic_description" label="Talk description" rows={7} maxLength={5000} value={draft.topic_description} onChange={(event) => update('topic_description', event.target.value)} error={errors.topic_description} />
          <TextInput id="tagsRaw" label="Topic tags" placeholder="cloud, ai, serverless" value={draft.tagsRaw} onChange={(event) => update('tagsRaw', event.target.value)} error={errors.tagsRaw} />
          <TextInput id="estimated_duration_minutes" type="number" min={5} max={480} label="Estimated duration (minutes)" value={draft.estimated_duration_minutes} onChange={(event) => update('estimated_duration_minutes', event.target.value)} error={errors.estimated_duration_minutes} />
        </div>
      ) : step === 2 ? (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <TextareaField
            id="speaker_bio"
            label="Speaker bio"
            rows={6}
            maxLength={2000}
            value={draft.speaker_bio}
            onChange={(event) => update('speaker_bio', event.target.value)}
            error={errors.speaker_bio}
            hint={
              defaultBioClean
                ? 'Pre-filled from your default speaker profile. You can customize it for this event.'
                : 'Published alongside your talk after approval.'
            }
          />
          {showSaveAsDefaultBio ? (
            <div className="ui-flex ui-items-start ui-gap-3">
              <Input
                type="checkbox"
                className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary"
                id="save_as_default_bio"
                checked={draft.saveAsDefaultBio}
                disabled={!draft.speaker_bio.trim() || submitting}
                onChange={(event) => update('saveAsDefaultBio', event.target.checked)}
              />
              <Label htmlFor="save_as_default_bio">
                Save this bio as my default speaker bio for future events
              </Label>
            </div>
          ) : null}
          <Card compact className="ui-flex ui-flex-col ui-gap-4">
            <div className="ui-flex ui-items-start ui-gap-3"><Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="speaker_share_slides" checked={draft.speaker_share_slides} onChange={(event) => update('speaker_share_slides', event.target.checked)} /><Label htmlFor="speaker_share_slides">Share slides with confirmed attendees</Label></div>
            {existingAttendee ?? (attendeeRegistrationClosed ? null : (
              <>
                <div className="ui-flex ui-items-start ui-gap-3">
                  <Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="apply_as_attendee" checked={applyAsAttendee} disabled={!registrationOpen} aria-describedby="speaker-attendee-hint" onChange={(event) => update('apply_as_attendee', event.target.checked)} />
                  <Label htmlFor="apply_as_attendee">Also apply to attend this event</Label>
                </div>
                <p id="speaker-attendee-hint" className="ui-m-0 text-sm text-text-muted">
                  {registrationOpen ? 'Organizers review your attendee application separately.' : 'The attendee application window is closed.'}
                </p>
                {applyAsAttendee ? (
                  <RegistrationApplicationFields
                    idPrefix={ATTENDEE_PREFIX}
                    questions={orderedQuestions}
                    draft={attendeeDraft}
                    errors={attendeeFieldErrors}
                    onReasonChange={(reason) => {
                      setAttendeeDraft((current) => ({ ...current, reason }));
                      clearError('attendee_reason');
                    }}
                    onAnswerChange={(id, value) => {
                      setAttendeeDraft((current) => ({ ...current, answers: { ...current.answers, [id]: value } }));
                      clearError(`attendee_answers.${id}`);
                    }}
                  />
                ) : null}
              </>
            ))}
          </Card>
        </div>
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Card compact className="ui-flex ui-flex-col ui-gap-3">
            <h3 className="ui-m-0 font-medium">Speaker proposal</h3>
            <dl className="ui-m-0 grid ui-gap-3 text-sm">
              <div><dt className="font-medium">Topic</dt><dd className="ui-m-0 break-words text-text-muted">{draft.topic_title.trim() || 'Not entered'}</dd></div>
              <div><dt className="font-medium">Description</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.topic_description.trim() || 'None'}</dd></div>
              <div><dt className="font-medium">Tags</dt><dd className="ui-m-0 break-words text-text-muted">{parsedTags.tags.join(', ') || 'None'}</dd></div>
              <div><dt className="font-medium">Duration</dt><dd className="ui-m-0 text-text-muted">{draft.estimated_duration_minutes ? `${draft.estimated_duration_minutes} min` : 'Not selected'}</dd></div>
              <div><dt className="font-medium">Speaker profile</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.speaker_bio.trim() || 'None'}</dd></div>
              <div><dt className="font-medium">Share slides</dt><dd className="ui-m-0 text-text-muted">{draft.speaker_share_slides ? 'Yes' : 'No'}</dd></div>
              {showSaveAsDefaultBio && draft.saveAsDefaultBio && draft.speaker_bio.trim() ? <div><dt className="font-medium">Save as default bio</dt><dd className="ui-m-0 text-text-muted">Yes</dd></div> : null}
            </dl>
          </Card>
          {attendee || existingAttendee ? (
            <Card compact className="ui-flex ui-flex-col ui-gap-3">
              <h3 className="ui-m-0 font-medium">Attendee application</h3>
              {attendee ? (
                <dl className="ui-m-0 grid ui-gap-3 text-sm">
                  <div><dt className="font-medium">Reason for attending</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{attendee.reason}</dd></div>
                  {attendee.answers.map(({ question_id, value }) => {
                    const question = orderedQuestions.find(({ id }) => id === question_id);
                    return (
                      <div key={question_id}>
                        <dt className="font-medium">{question?.label}</dt>
                        <dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{displayAnswer(value)}</dd>
                      </div>
                    );
                  })}
                </dl>
              ) : existingAttendee}
            </Card>
          ) : null}
          <TextareaField id="notes_to_admin" label="Notes to organizers (optional)" rows={4} maxLength={2000} value={draft.notes_to_admin} onChange={(event) => update('notes_to_admin', event.target.value)} error={errors.notes_to_admin} />
          <div className="ui-flex ui-flex-col ui-gap-1">
            <div className="ui-flex ui-items-start ui-gap-3">
              <Input
                type="checkbox"
                className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary"
                id="consent"
                required
                checked={consent}
                aria-invalid={(attemptedSubmit && Boolean(errors.consent)) || undefined}
                aria-describedby={attemptedSubmit && errors.consent ? 'consent-error' : undefined}
                onChange={(event) => {
                  setConsent(event.target.checked);
                  setLocalErrors((current) => { const next = { ...current }; delete next.consent; return next; });
                }}
              />
              <Label htmlFor="consent">I confirm that this information is accurate and agree to organizer review.</Label>
            </div>
            {attemptedSubmit && errors.consent ? <p id="consent-error" className="ui-m-0 text-sm font-medium text-status-error-text" role="alert">{errors.consent}</p> : null}
          </div>
        </div>
      )}

      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-3 border-t border-border-hairline pt-5">
        <Button size="lg" variant="secondary" onClick={step === 1 ? onCancel : () => setStep((current) => current - 1)}>{step === 1 ? 'Cancel' : 'Back'}</Button>
        {step < 3 ? <Button size="lg" onClick={continueStep} disabled={reloadingQuestions || (step === 2 && applyAsAttendee && Boolean(onReloadQuestions))}>{step === 2 && attendeeRegistrationClosed ? 'Continue with speaker proposal only' : 'Continue'}</Button> : <Button size="lg" type="submit" loading={submitting} disabled={submitDisabled}>Submit a talk</Button>}
      </div>
      {unsavedDialog}
    </form>
  );
}
