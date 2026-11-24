import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { Check, Copy, Save } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { TextareaField, TextInput } from '../ui/FormFields';
import { parseTagsInput } from '../../lib/validation';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import type { SubmissionPayload } from '../../types/api';

interface DraftState {
  topic_title: string;
  topic_description: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  speaker_bio: string;
  speaker_share_slides: boolean;
  apply_as_attendee: boolean;
  notes_to_admin: string;
}

const EMPTY_DRAFT: DraftState = {
  topic_title: '', topic_description: '', tagsRaw: '', estimated_duration_minutes: '',
  speaker_bio: '', speaker_share_slides: false, apply_as_attendee: false, notes_to_admin: '',
};

function formatDeadline(value: string | null): string {
  if (!value) return 'when the event starts';
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'Asia/Ho_Chi_Minh', day: '2-digit', month: '2-digit', year: 'numeric',
    hour: '2-digit', minute: '2-digit', hour12: false,
  }).format(new Date(value));
}

function firstErrorId(errors: Record<string, string>): string | undefined {
  return Object.keys(errors)[0];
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
  hasIntakeQuestions = false,
  submitting,
  formError,
  fieldErrors,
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
  hasIntakeQuestions?: boolean;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onSubmit: (payload: SubmissionPayload) => Promise<boolean>;
  onCancel: () => void;
}) {
  const storageKey = `fcaj:speaker-draft:${eventId}:${userId}`;
  const defaultBioClean = defaultSpeakerBio ?? '';
  const [step, setStep] = useState(1);
  const [draft, setDraft] = useState<DraftState>(() => {
    try {
      const stored = localStorage.getItem(storageKey);
      if (stored) {
        const parsed = JSON.parse(stored) as Partial<DraftState>;
        return {
          ...EMPTY_DRAFT,
          ...parsed,
          topic_title: parsed.topic_title || initialTopicTitle,
          speaker_bio: parsed.speaker_bio || defaultBioClean,
        };
      }
      return { ...EMPTY_DRAFT, topic_title: initialTopicTitle, speaker_bio: defaultBioClean };
    } catch {
      return { ...EMPTY_DRAFT, topic_title: initialTopicTitle, speaker_bio: defaultBioClean };
    }
  });
  const [saveAsDefaultBio, setSaveAsDefaultBio] = useState(false);
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});
  const [saveStatus, setSaveStatus] = useState('');
  const [saveFailed, setSaveFailed] = useState(false);
  const [consent, setConsent] = useState(false);
  const [attemptedSubmit, setAttemptedSubmit] = useState(false);
  const isClosed = !windowOpen;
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
        saveAsDefaultBio ||
        consent,
    );
  const { dialog: unsavedDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    hasUnsavedDraft && !submitting,
  );

  const update = <K extends keyof DraftState>(key: K, value: DraftState[K]) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setLocalErrors((current) => { const next = { ...current }; delete next[key]; return next; });
  };

  const saveDraft = () => {
    try {
      localStorage.setItem(storageKey, JSON.stringify(draft));
      const time = new Intl.DateTimeFormat('en-US', {
        timeZone: 'Asia/Ho_Chi_Minh', hour: '2-digit', minute: '2-digit', hour12: false,
      }).format(new Date());
      setSaveStatus(`Draft saved at ${time} GMT+7`);
      setSaveFailed(false);
    } catch {
      setSaveStatus('Could not save the draft on this device. Copy your content before leaving this page.');
      setSaveFailed(true);
    }
  };

  useEffect(() => {
    const timer = window.setTimeout(saveDraft, 150);
    return () => window.clearTimeout(timer);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);

  const parsedTags = useMemo(() => parseTagsInput(draft.tagsRaw), [draft.tagsRaw]);
  const validate = (targetStep = step): Record<string, string> => {
    const errors: Record<string, string> = {};
    if (targetStep === 1 || targetStep === 3) {
      if (draft.topic_title.trim().length < 3 || draft.topic_title.trim().length > 200) errors.topic_title = 'Topic title must be between 3 and 200 characters.';
      if (draft.topic_description.trim().length > 5000) errors.topic_description = 'Topic description must be no more than 5,000 characters.';
      if (parsedTags.error) errors.tagsRaw = parsedTags.error;
      const duration = Number(draft.estimated_duration_minutes);
      if (draft.estimated_duration_minutes && (!Number.isInteger(duration) || duration < 5 || duration > 480)) errors.estimated_duration_minutes = 'Duration must be between 5 and 480 minutes.';
    }
    if (targetStep === 2 || targetStep === 3) {
      if (draft.speaker_bio.trim().length > 2000) errors.speaker_bio = 'Speaker bio must be no more than 2,000 characters.';
    }
    if ((targetStep === 3) && draft.notes_to_admin.trim().length > 2000) errors.notes_to_admin = 'Notes must be no more than 2,000 characters.';
    if (targetStep === 3 && !consent) errors.consent = 'Confirm the information before submitting your proposal.';
    return errors;
  };

  const continueStep = () => {
    const errors = validate(step);
    setLocalErrors(errors);
    const first = firstErrorId(errors);
    if (first) { document.getElementById(first)?.focus(); return; }
    setStep((current) => Math.min(3, current + 1));
    window.scrollTo({ top: 0, behavior: 'smooth' });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setAttemptedSubmit(true);
    const errors = validate(3);
    setLocalErrors(errors);
    const first = firstErrorId(errors);
    if (first) { setStep(first === 'notes_to_admin' || first === 'consent' ? 3 : first.startsWith('topic') || first === 'tagsRaw' || first === 'estimated_duration_minutes' ? 1 : 2); window.setTimeout(() => document.getElementById(first)?.focus()); return; }
    if (isClosed) return;
    bypassNextNavigation();
    const submitted = await onSubmit({
      topic_title: draft.topic_title.trim(),
      topic_description: draft.topic_description.trim() || null,
      tags: parsedTags.tags,
      estimated_duration_minutes: draft.estimated_duration_minutes ? Number(draft.estimated_duration_minutes) : null,
      speaker_bio: draft.speaker_bio.trim() || null,
      speaker_share_slides: draft.speaker_share_slides,
      ...(showSaveAsDefaultBio && saveAsDefaultBio && draft.speaker_bio.trim()
        ? { save_as_default_bio: true }
        : {}),
      apply_as_attendee: draft.apply_as_attendee && registrationOpen,
      notes_to_admin: draft.notes_to_admin.trim() || null,
    });
    if (submitted) localStorage.removeItem(storageKey);
  };

  const copyDraft = async () => {
    const text = [draft.topic_title, draft.topic_description, draft.speaker_bio, draft.tagsRaw, draft.notes_to_admin].filter(Boolean).join('\n\n');
    try { await navigator.clipboard.writeText(text); setSaveStatus('Draft copied.'); } catch { setSaveStatus('Could not copy automatically. Select and copy the form content.'); }
  };

  const errors = { ...fieldErrors, ...localErrors };
  return (
    <form className="ui-flex ui-flex-col ui-gap-6" onSubmit={submit} noValidate>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 border-b border-border-hairline pb-5">
        <div>
          <p className="ui-m-0 font-mono text-sm font-medium tabular-nums">Step {step}/3</p>
          <h2 className="ui-mt-2 ui-m-0 text-lg font-semibold text-text-strong">
            {step === 1 ? 'Talk content' : step === 2 ? 'Speaker profile' : 'Confirm'}
          </h2>
        </div>
        <Button variant="outline" size="sm" onClick={saveDraft}><Save className="size-ext-16" aria-hidden="true" />Save draft</Button>
      </div>

      <p className="ui-m-0 font-mono text-sm tabular-nums text-text-muted">
        {deadline ? `Proposals accepted until ${formatDeadline(deadline)} GMT+7` : 'Proposals accepted until the event starts.'}
      </p>
      {isClosed ? <Alert tone="destructive">The call for proposals is closed. You can still read and copy your draft.</Alert> : null}
      {formError ? <Alert tone="destructive">{formError}</Alert> : null}
      <p className={`ui-m-0 text-sm ${saveFailed ? 'text-status-error-text' : 'text-text-muted'}`} role="status" aria-live="polite">{saveStatus}</p>
      {saveFailed ? <Button variant="outline" size="sm" className="self-start" onClick={() => void copyDraft()}><Copy className="size-ext-16" aria-hidden="true" />Copy draft</Button> : null}

      {step === 1 ? (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <TextInput id="topic_title" label="Topic title" required value={draft.topic_title} onBlur={() => setLocalErrors(validate(1))} onChange={(event) => update('topic_title', event.target.value)} error={errors.topic_title} />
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
                checked={saveAsDefaultBio}
                disabled={!draft.speaker_bio.trim() || submitting}
                onChange={(event) => setSaveAsDefaultBio(event.target.checked)}
              />
              <Label htmlFor="save_as_default_bio">
                Save this bio as my default speaker bio for future events
              </Label>
            </div>
          ) : null}
          <Card compact className="ui-flex ui-flex-col ui-gap-4">
            <div className="ui-flex ui-items-start ui-gap-3"><Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="speaker_share_slides" checked={draft.speaker_share_slides} onChange={(event) => update('speaker_share_slides', event.target.checked)} /><Label htmlFor="speaker_share_slides">Share slides with confirmed attendees</Label></div>
            <div className="ui-flex ui-items-start ui-gap-3"><Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="apply_as_attendee" checked={draft.apply_as_attendee} disabled={!registrationOpen} onChange={(event) => update('apply_as_attendee', event.target.checked)} /><Label htmlFor="apply_as_attendee">Also apply to attend this event</Label></div>
            <p className="ui-m-0 text-sm text-text-muted">This creates a separate attendee application for admin review now. Its outcome is independent of your speaker proposal.</p>
            {draft.apply_as_attendee && hasIntakeQuestions ? (
              <p className="ui-m-0 text-xs text-text-muted">
                Note: If this event has custom attendee intake questions, submit your speaker proposal first and complete or update attendee intake details on the event page if prompted.
              </p>
            ) : null}
            {!registrationOpen ? <p className="ui-m-0 text-sm text-text-muted">The attendee application window is closed.</p> : null}
          </Card>
        </div>
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Card compact className="ui-flex ui-flex-col ui-gap-3">
            <p className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-medium"><Check className="size-ext-16" aria-hidden="true" />Review before submitting</p>
            <dl className="ui-m-0 grid ui-gap-3 text-sm">
              <div><dt className="font-medium">Topic</dt><dd className="ui-m-0 break-words text-text-muted">{draft.topic_title || 'Not entered'}</dd></div>
              <div><dt className="font-medium">Description</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.topic_description || 'None'}</dd></div>
              <div><dt className="font-medium">Tags</dt><dd className="ui-m-0 break-words text-text-muted">{parsedTags.tags.join(', ') || 'None'}</dd></div>
              <div><dt className="font-medium">Duration</dt><dd className="ui-m-0 text-text-muted">{draft.estimated_duration_minutes ? `${draft.estimated_duration_minutes} min` : 'Not selected'}</dd></div>
              <div><dt className="font-medium">Speaker profile</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.speaker_bio || 'None'}</dd></div>
              <div><dt className="font-medium">Share slides</dt><dd className="ui-m-0 text-text-muted">{draft.speaker_share_slides ? 'Yes' : 'No'}</dd></div>
              <div><dt className="font-medium">Also apply to attend</dt><dd className="ui-m-0 text-text-muted">{draft.apply_as_attendee ? 'Yes' : 'No'}</dd></div>
              <div><dt className="font-medium">Notes to organizers</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.notes_to_admin || 'None'}</dd></div>
            </dl>
          </Card>
          <TextareaField id="notes_to_admin" label="Notes to organizers (optional)" rows={4} maxLength={2000} value={draft.notes_to_admin} onChange={(event) => update('notes_to_admin', event.target.value)} error={errors.notes_to_admin} />
          <div className="ui-flex ui-flex-col ui-gap-1">
            <div className="ui-flex ui-items-start ui-gap-3">
              <Input
                type="checkbox"
                className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary"
                id="consent"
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
        {step < 3 ? <Button size="lg" onClick={continueStep}>Continue</Button> : <Button size="lg" type="submit" loading={submitting} disabled={isClosed} aria-disabled={isClosed || undefined}>Submit a talk</Button>}
      </div>
      {unsavedDialog}
    </form>
  );
}
