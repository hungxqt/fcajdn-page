import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ExternalLink, FileText, Save, Video } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextareaField, TextInput } from '../ui/FormFields';
import { RemoteUpdateNotice } from '../ui/RemoteUpdateNotice';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { updateAdminEventRecap } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  countChars,
  EVENT_RECAP_MAX_CHARS,
  RESOURCE_URL_MAX_LENGTH,
  toSafeHttpsHref,
  validateEventRecapMarkdown,
  validateOptionalHttpsUrl,
} from '../../lib/validation';
import type { AdminEventView } from '../../types/api';

interface AdminEventRecapTabProps {
  event: AdminEventView;
  onUpdated: () => Promise<void> | void;
}

export function AdminEventRecapTab({ event, onUpdated }: AdminEventRecapTabProps) {
  const initialRecap = event.recap_markdown ?? '';
  const initialRecordingUrl = event.recording_url ?? '';

  const [recapMarkdown, setRecapMarkdown] = useState(initialRecap);
  const [recordingUrl, setRecordingUrl] = useState(initialRecordingUrl);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const canManageRecap = event.status === 'published' || event.status === 'completed';
  const [prevSyncedRecap, setPrevSyncedRecap] = useState(initialRecap);
  const [prevSyncedRecording, setPrevSyncedRecording] = useState(initialRecordingUrl);
  const isDirty =
    recapMarkdown !== prevSyncedRecap || recordingUrl !== prevSyncedRecording;
  const dirtyRef = useRef(isDirty);
  useEffect(() => {
    dirtyRef.current = isDirty;
  }, [isDirty]);

  useEffect(() => {
    if (
      !dirtyRef.current &&
      (initialRecap !== prevSyncedRecap || initialRecordingUrl !== prevSyncedRecording)
    ) {
      setRecapMarkdown(initialRecap);
      setRecordingUrl(initialRecordingUrl);
      setPrevSyncedRecap(initialRecap);
      setPrevSyncedRecording(initialRecordingUrl);
    }
  }, [initialRecap, initialRecordingUrl, prevSyncedRecap, prevSyncedRecording]);

  const {
    hasRemoteUpdate: hasRemoteRecapUpdate,
    dismiss: dismissRemoteRecapUpdate,
    markSynced: markRecapSynced,
    syncNow: syncLatestRecap,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: [`event:${event.id}:detail`],
    enabled: Boolean(event.id),
    isDirty: canManageRecap && isDirty && !saving,
    onCleanUpdate: async () => {
      await onUpdated();
    },
  });

  const { dialog: unsavedDialog } = useUnsavedChangesGuard(canManageRecap && isDirty && !saving);

  const safePreviewRecordingHref = toSafeHttpsHref(recordingUrl, RESOURCE_URL_MAX_LENGTH);
  const previewMarkdown = canManageRecap ? recapMarkdown : initialRecap;
  const savedRecordingHref = toSafeHttpsHref(initialRecordingUrl, RESOURCE_URL_MAX_LENGTH);
  const recapLength = countChars(recapMarkdown.trim());

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!canManageRecap || saving) return;

    const errs: Record<string, string> = {};
    const recapErr = validateEventRecapMarkdown(recapMarkdown);
    if (recapErr) errs.recap_markdown = recapErr;

    const urlErr = validateOptionalHttpsUrl(
      recordingUrl,
      'Event recording URL',
      RESOURCE_URL_MAX_LENGTH,
    );
    if (urlErr) errs.recording_url = urlErr;

    setFieldErrors(errs);
    setFormError(null);
    setSaveSuccess(null);
    if (Object.keys(errs).length > 0) return;

    setSaving(true);
    try {
      await updateAdminEventRecap(event.id, {
        recap_markdown: recapMarkdown.trim() || null,
        recording_url: recordingUrl.trim() || null,
      });
      setPrevSyncedRecap(recapMarkdown);
      setPrevSyncedRecording(recordingUrl);
      markRecapSynced();
      setSaveSuccess('Event recap and recording updated.');
      await onUpdated();
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <RemoteUpdateNotice
        visible={hasRemoteRecapUpdate}
        message="Event recap or recording was updated elsewhere. Your unsaved edits were preserved."
        onSyncLatest={() =>
          syncLatestRecap(async () => {
            await onUpdated();
            setRecapMarkdown(event.recap_markdown ?? '');
            setRecordingUrl(event.recording_url ?? '');
            setPrevSyncedRecap(event.recap_markdown ?? '');
            setPrevSyncedRecording(event.recording_url ?? '');
          })
        }
        onDismiss={dismissRemoteRecapUpdate}
      />
      <Card compact>
        <h2 className="section-title mb-1">Post-event recap &amp; main recording</h2>
        <p className="text-sm text-subtle m-0">
          Publish an organizer recap (Markdown) and link to the full event recording. Changes
          appear in the Knowledge Hub section of the public event page.
        </p>

        {!canManageRecap ? (
          <Alert tone="info" className="mt-4">
            Event recap and recording links can be edited once the event is published or completed.
          </Alert>
        ) : null}

        {canManageRecap && formError ? (
          <Alert tone="destructive" className="mt-4">
            {formError}
          </Alert>
        ) : null}
        {canManageRecap && saveSuccess ? (
          <Alert tone="success" className="mt-4">
            {saveSuccess}
          </Alert>
        ) : null}

        {canManageRecap ? <form className="form-stack mt-4" onSubmit={handleSubmit} noValidate>
          <TextInput
            id="event-recap-recording-url"
            type="url"
            label="Main event recording URL (optional)"
            maxLength={RESOURCE_URL_MAX_LENGTH}
            placeholder="https://video.example.org/events/..."
            value={recordingUrl}
            disabled={saving}
            onChange={(e) => setRecordingUrl(e.target.value)}
            error={fieldErrors.recording_url}
            hint="Public https:// link to the full event recording or playlist (up to 2,048 characters). Leave blank to clear."
          />

          <div>
            <TextareaField
              id="event-recap-markdown"
              label="Event recap (Markdown, optional)"
              rows={8}
              value={recapMarkdown}
              disabled={saving}
              onChange={(e) => setRecapMarkdown(e.target.value)}
              error={fieldErrors.recap_markdown}
              placeholder="Summarize highlights, key takeaways, or notes for attendees..."
            />
            <div className="mt-1 flex items-center justify-between text-xs text-text-subtle tabular-nums">
              <span>Safe Markdown subset rendered publicly after saving.</span>
              <span>
                {recapLength.toLocaleString()} / {EVENT_RECAP_MAX_CHARS.toLocaleString()} chars
              </span>
            </div>
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
            <Button
              type="submit"
              disabled={saving || !isDirty}
              loading={saving}
            >
              <Save size={14} aria-hidden="true" />
              Save recap &amp; recording
            </Button>
            {safePreviewRecordingHref ? (
              <a
                href={safePreviewRecordingHref}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
              >
                <Video size={14} aria-hidden="true" />
                Open recording link
                <ExternalLink size={12} aria-hidden="true" />
              </a>
            ) : null}
          </div>
        </form> : savedRecordingHref ? (
          <a className="link-underline mt-2 inline-block text-sm" href={savedRecordingHref} target="_blank" rel="noopener noreferrer">
            Open recording link
          </a>
        ) : null}
      </Card>

      {previewMarkdown.trim() ? (
        <Card>
          <div className="ui-flex ui-items-center ui-gap-2 mb-3">
            <FileText size={16} aria-hidden="true" />
            <h3 className="section-title m-0">Public recap preview</h3>
          </div>
          <div className="max-h-80 overflow-y-auto">
            <SafeMarkdown content={previewMarkdown} />
          </div>
        </Card>
      ) : null}

      {unsavedDialog}
    </div>
  );
}
