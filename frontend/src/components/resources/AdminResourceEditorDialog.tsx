import { useEffect, useState, type FormEvent } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField, TextInput } from '../ui/FormFields';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import { TagMultiSelect } from '../ui/TagMultiSelect';
import { getTagSuggestions } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { createAdminResource, updateAdminResource } from '../../lib/resourcesApi';
import { countChars, validateOptionalHttpsUrl } from '../../lib/validation';
import type {
  AdminCuratedResourceView,
  CuratedResourceKind,
  ResourceHealthStatus,
  ResourceStatus,
  TagSuggestionView,
} from '../../types/api';

export interface AdminResourceEditorDialogProps {
  open: boolean;
  editing: AdminCuratedResourceView | null;
  lockedEventId?: string;
  lockedEventTitle?: string;
  isGlobalAdmin: boolean;
  onClose: () => void;
  onSaved: (item: AdminCuratedResourceView, created: boolean) => void;
}

export function AdminResourceEditorDialog({
  open,
  editing,
  lockedEventId,
  lockedEventTitle,
  isGlobalAdmin,
  onClose,
  onSaved,
}: AdminResourceEditorDialogProps) {
  const [saving, setSaving] = useState(false);

  return (
    <Modal
      open={open}
      title={editing ? 'Edit curated resource' : 'Add curated resource'}
      size="lg"
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      {open ? (
        <AdminResourceEditorForm
          key={editing?.id ?? `new-${lockedEventId ?? 'global'}`}
          editing={editing}
          lockedEventId={lockedEventId}
          lockedEventTitle={lockedEventTitle}
          isGlobalAdmin={isGlobalAdmin}
          saving={saving}
          setSaving={setSaving}
          onClose={onClose}
          onSaved={onSaved}
        />
      ) : null}
    </Modal>
  );
}

function AdminResourceEditorForm({
  editing,
  lockedEventId,
  lockedEventTitle,
  isGlobalAdmin,
  saving,
  setSaving,
  onClose,
  onSaved,
}: {
  editing: AdminCuratedResourceView | null;
  lockedEventId?: string;
  lockedEventTitle?: string;
  isGlobalAdmin: boolean;
  saving: boolean;
  setSaving: (value: boolean) => void;
  onClose: () => void;
  onSaved: (item: AdminCuratedResourceView, created: boolean) => void;
}) {
  const [title, setTitle] = useState(editing?.title ?? '');
  const [description, setDescription] = useState(editing?.description ?? '');
  const [resourceKind, setResourceKind] = useState<CuratedResourceKind>(
    editing?.resource_kind ?? 'guide',
  );
  const [url, setUrl] = useState(editing?.url ?? '');
  const [tags, setTags] = useState<string[]>(editing?.tags ?? []);
  const [eventId, setEventId] = useState(lockedEventId ?? editing?.event?.id ?? '');
  const [seriesId, setSeriesId] = useState(editing?.series?.id ?? '');
  const [isFeatured, setIsFeatured] = useState(editing?.is_featured ?? false);
  const [status, setStatus] = useState<ResourceStatus>(editing?.status ?? 'published');
  const [healthStatus, setHealthStatus] = useState<ResourceHealthStatus>(
    editing?.health_status ?? 'healthy',
  );

  const [suggestions, setSuggestions] = useState<TagSuggestionView[]>([]);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    const controller = new AbortController();
    void getTagSuggestions(controller.signal)
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.tags)) {
          setSuggestions(res.tags);
        }
      })
      .catch(() => {});
    return () => controller.abort();
  }, []);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (saving) return;

    const errs: Record<string, string> = {};
    const cleanTitle = title.trim();
    const titleLen = countChars(cleanTitle);
    if (titleLen < 3 || titleLen > 180) {
      errs.title = 'Title must be between 3 and 180 characters.';
    }

    const cleanUrl = url.trim();
    if (!cleanUrl) {
      errs.url = 'Resource URL is required.';
    } else {
      const urlErr = validateOptionalHttpsUrl(cleanUrl, 'Resource URL', 1024);
      if (urlErr) errs.url = urlErr;
    }

    if (description.includes('\0')) {
      errs.description = 'Description contains an invalid character.';
    } else if (countChars(description.trim()) > 2000) {
      errs.description = 'Description must not exceed 2000 characters.';
    }

    const effectiveEventId = (lockedEventId ?? eventId).trim();
    if (!editing && !isGlobalAdmin && !effectiveEventId) {
      errs.event_id = 'Co-organizers must attach curated resources to an assigned event UUID.';
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSaving(true);
    setFormError(null);
    try {
      if (editing) {
        const updated = await updateAdminResource(editing.id, {
          title: cleanTitle,
          description: description.trim() || null,
          resource_kind: resourceKind,
          url: cleanUrl,
          tags,
          event_id: lockedEventId ? undefined : effectiveEventId || null,
          series_id: seriesId.trim() || null,
          status,
          health_status: healthStatus,
          is_featured: isFeatured,
        });
        onSaved(updated, false);
      } else {
        const created = await createAdminResource({
          title: cleanTitle,
          description: description.trim() || undefined,
          resource_kind: resourceKind,
          url: cleanUrl,
          tags,
          event_id: effectiveEventId || undefined,
          series_id: seriesId.trim() || undefined,
          is_featured: isFeatured,
        });
        onSaved(created, true);
      }
      onClose();
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <form className="ui-flex flex-col gap-4" onSubmit={(e) => void handleSubmit(e)} noValidate>
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="sm:col-span-2">
            <TextInput
              id="admin-resource-title"
              label="Title"
              required
              maxLength={180}
              disabled={saving}
              placeholder="e.g. AWS Serverless Lambda Best Practices Guide"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              error={fieldErrors.title}
            />
          </div>
          <div className="ui-flex flex-col gap-1">
            <label htmlFor="admin-resource-kind" className="text-sm font-medium text-text-strong">
              Kind
            </label>
            <NativeSelect
              id="admin-resource-kind"
              value={resourceKind}
              disabled={saving}
              onChange={(e) => setResourceKind(e.target.value as CuratedResourceKind)}
            >
              <option value="guide">Guide / workshop doc</option>
              <option value="external_link">External link</option>
            </NativeSelect>
          </div>
        </div>

        <TextInput
          id="admin-resource-url"
          type="url"
          label="HTTPS URL"
          required
          maxLength={1024}
          disabled={saving}
          placeholder="https://docs.aws.amazon.com/..."
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          error={fieldErrors.url}
        />

        <TextareaField
          id="admin-resource-description"
          label="Summary (optional)"
          rows={3}
          maxLength={2000}
          disabled={saving}
          placeholder="Explain what members will learn or find in this resource..."
          value={description}
          onChange={(e) => setDescription(e.target.value)}
          error={fieldErrors.description}
        />

        <TagMultiSelect
          id="admin-resource-tags"
          label="AWS service / topic tags (up to 8)"
          value={tags}
          onChange={setTags}
          suggestions={suggestions}
          maxTags={8}
          disabled={saving}
          error={fieldErrors.tags}
        />

        {lockedEventId ? (
          <p className="ui-m-0 text-xs text-text-muted">
            Linked event: <strong className="text-text-strong">{lockedEventTitle ?? lockedEventId}</strong>
          </p>
        ) : (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <TextInput
              id="admin-resource-event-id"
              label={isGlobalAdmin ? 'Event UUID (optional)' : 'Assigned event UUID (required)'}
              required={!isGlobalAdmin}
              disabled={saving}
              placeholder="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
              value={eventId}
              onChange={(e) => setEventId(e.target.value)}
              error={fieldErrors.event_id}
            />
            <TextInput
              id="admin-resource-series-id"
              label="Series UUID (optional)"
              disabled={saving}
              placeholder="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
              value={seriesId}
              onChange={(e) => setSeriesId(e.target.value)}
              error={fieldErrors.series_id}
            />
          </div>
        )}

        {editing ? (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="ui-flex flex-col gap-1">
              <label htmlFor="admin-resource-status" className="text-sm font-medium text-text-strong">
                Publication status
              </label>
              <NativeSelect
                id="admin-resource-status"
                value={status}
                disabled={saving}
                onChange={(e) => setStatus(e.target.value as ResourceStatus)}
              >
                <option value="published">Published</option>
                <option value="archived">Archived (hidden)</option>
              </NativeSelect>
            </div>
            <div className="ui-flex flex-col gap-1">
              <label htmlFor="admin-resource-health" className="text-sm font-medium text-text-strong">
                Link health status
              </label>
              <NativeSelect
                id="admin-resource-health"
                value={healthStatus}
                disabled={saving}
                onChange={(e) => setHealthStatus(e.target.value as ResourceHealthStatus)}
              >
                <option value="healthy">Healthy</option>
                <option value="needs_review">Needs review</option>
                <option value="outdated">Outdated (show notice)</option>
                <option value="broken">Broken (hidden publicly)</option>
              </NativeSelect>
            </div>
          </div>
        ) : null}

      <div className="flex items-center gap-2">
        <Input
          type="checkbox"
          id="admin-resource-featured"
          className="size-7 min-w-7 shrink-0 p-0"
          checked={isFeatured}
          disabled={saving}
          onChange={(e) => setIsFeatured(e.target.checked)}
        />
        <Label htmlFor="admin-resource-featured">Pin as featured resource</Label>
      </div>

        <div className="ui-flex flex-wrap justify-end gap-2 border-0 border-t border-solid border-border-hairline pt-3">
          <Button type="button" variant="secondary" disabled={saving} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" loading={saving} disabled={saving}>
            {editing ? 'Save resource' : 'Create resource'}
          </Button>
        </div>
      </form>
  );
}
