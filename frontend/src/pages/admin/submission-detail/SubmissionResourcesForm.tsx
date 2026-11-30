import { Lock } from 'lucide-react';
import { useId } from 'react';
import { Button } from '../../../components/ui/Button';
import { TextInput } from '../../../components/ui/FormFields';
import type { SubmissionDetailController } from './useSubmissionDetailPage';

export function SubmissionResourcesForm({
  controller,
  canEdit,
  headingLevel,
}: {
  controller: SubmissionDetailController;
  canEdit: boolean;
  headingLevel: 'h2' | 'h3';
}) {
  const headingId = useId();
  const Heading = headingLevel;
  const {
    recordingUrl, setRecordingUrl, repoUrl, setRepoUrl, resourcesLocked, setResourcesLocked,
    resourceFieldErrors, savingResources, handleSaveResources,
  } = controller;
  const disabled = !canEdit || savingResources;

  return (
    <section aria-labelledby={headingId}>
      <Heading id={headingId} className="section-title mb-1">Talk recording &amp; repository links</Heading>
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
            disabled={disabled}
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
            disabled={disabled}
            value={repoUrl}
            onChange={(e) => setRepoUrl(e.target.value)}
            error={resourceFieldErrors.repo_url}
          />
        </div>

        <label className="ui-flex items-center gap-2 text-sm text-text-default cursor-pointer select-none">
          <input
            type="checkbox"
            checked={resourcesLocked}
            disabled={disabled}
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
            disabled={disabled}
            loading={savingResources}
          >
            Save talk resources
          </Button>
        </div>
      </form>
    </section>
  );
}
