import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { BookmarkPlus, FolderKanban, RotateCcw, Save } from 'lucide-react';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { RemoteUpdateNotice } from '../ui/RemoteUpdateNotice';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import {
  applyAdminLabChecklistTemplate,
  archiveAdminLabChecklistTemplate,
  createAdminLabChecklistTemplate,
  getAdminEventLabChecklist,
  listAdminLabChecklistTemplates,
  replaceAdminEventLabChecklist,
  updateAdminLabChecklistTemplate,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { countChars } from '../../lib/validation';
import type {
  AdminEventLabChecklistView,
  AdminLabChecklistItemStatView,
  ApplyLabTemplateMode,
  EventStatus,
  LabChecklistTemplateView,
  UpdateLabChecklistTemplateRequest,
} from '../../types/api';
import { ChecklistTemplateEditor } from '../checklists/ChecklistTemplateEditor';
import {
  toLabChecklistItemInput,
  validateChecklistDrafts,
  type ChecklistEditorItemDraft,
} from '../checklists/checklistDraftUtils';
import { getLabChecklistCategoryMeta } from '../checklists/labCategories';
import { LabTemplatePickerModal } from './LabTemplatePickerModal';

function itemStatToDraft(item: AdminLabChecklistItemStatView): ChecklistEditorItemDraft {
  return {
    key: item.id,
    id: item.id,
    title: item.title,
    description: item.description ?? '',
    category: item.category,
    resource_url: item.resource_url ?? '',
    resource_label: item.resource_label ?? '',
    estimated_minutes: item.estimated_minutes != null ? String(item.estimated_minutes) : '',
    is_required: item.is_required,
  };
}

function serializeDrafts(drafts: ChecklistEditorItemDraft[]): string {
  return JSON.stringify(
    drafts.map((d) => ({
      id: d.id,
      title: d.title,
      description: d.description,
      category: d.category,
      resource_url: d.resource_url,
      resource_label: d.resource_label,
      estimated_minutes: d.estimated_minutes,
      is_required: d.is_required,
    })),
  );
}

export interface AdminEventLabChecklistTabProps {
  eventId: string;
  eventStatus: EventStatus;
  isGlobalAdmin: boolean;
}

/**
 * Organizer tab (`"lab-checklist"`) inside `AdminEventDetailView` showing aggregate participant
 * readiness KPIs, per-step completion bars, declarative checklist editor, and reusable templates.
 */
export function AdminEventLabChecklistTab({
  eventId,
  eventStatus,
  isGlobalAdmin,
}: AdminEventLabChecklistTabProps) {
  const [data, setData] = useState<AdminEventLabChecklistView | null>(null);
  const [drafts, setDrafts] = useState<ChecklistEditorItemDraft[]>([]);
  const [baselineJson, setBaselineJson] = useState('[]');
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const [pickerOpen, setPickerOpen] = useState(false);
  const [templates, setTemplates] = useState<LabChecklistTemplateView[]>([]);
  const [templatesLoading, setTemplatesLoading] = useState(false);
  const [templatesError, setTemplatesError] = useState<string | null>(null);
  const [templateBusy, setTemplateBusy] = useState(false);

  const [saveModalOpen, setSaveModalOpen] = useState(false);
  const [tplName, setTplName] = useState('');
  const [tplDescription, setTplDescription] = useState('');
  const [tplModalErrors, setTplModalErrors] = useState<Record<string, string>>({});
  const saveModalFormId = useId();
  const baseId = useId();

  const hasUnsavedChanges = serializeDrafts(drafts) !== baselineJson;
  useUnsavedChangesGuard(hasUnsavedChanges);
  const dataRef = useRef(data);
  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  const applyView = useCallback((view: AdminEventLabChecklistView) => {
    const nextDrafts = view.readiness.items.map(itemStatToDraft);
    setData(view);
    setDrafts(nextDrafts);
    setBaselineJson(serializeDrafts(nextDrafts));
    setFieldErrors({});
  }, []);

  const loadChecklist = useCallback((silent = false) => {
    const skipSpinner = silent && dataRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setLoadError(null);
    }
    return getAdminEventLabChecklist(eventId)
      .then((view) => {
        if (silent) {
          setData(view);
        } else {
          applyView(view);
        }
      })
      .catch((err) => {
        if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!skipSpinner) setLoading(false);
      });
  }, [applyView, eventId]);

  const {
    hasRemoteUpdate: hasRemoteLabUpdate,
    dismiss: dismissRemoteLabUpdate,
    markSynced: markLabSynced,
    syncNow: syncLatestLab,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_resources',
    topics: [`event:${eventId}:lab`],
    enabled: Boolean(eventId),
    isDirty: hasUnsavedChanges && !saving,
    onCleanUpdate: async () => {
      const view = await getAdminEventLabChecklist(eventId);
      applyView(view);
    },
  });

  useEffect(() => {
    const controller = new AbortController();
    getAdminEventLabChecklist(eventId, controller.signal)
      .then((view) => {
        if (controller.signal.aborted) return;
        setLoadError(null);
        applyView(view);
      })
      .catch((err) => {
        if (!controller.signal.aborted) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [applyView, eventId]);

  const loadTemplates = useCallback(async () => {
    setTemplatesLoading(true);
    setTemplatesError(null);
    try {
      const res = await listAdminLabChecklistTemplates();
      setTemplates(res.data);
    } catch (err) {
      setTemplatesError(getFriendlyErrorMessage(err));
    } finally {
      setTemplatesLoading(false);
    }
  }, []);

  const openPicker = () => {
    setPickerOpen(true);
    void loadTemplates();
  };

  const handleSaveEventChecklist = async (e: FormEvent) => {
    e.preventDefault();
    if (saving) return;
    setSaveError(null);
    setSaveSuccess(null);

    const validationErrs = validateChecklistDrafts(drafts, { requireNonEmpty: false });
    if (Object.keys(validationErrs).length > 0) {
      setFieldErrors(validationErrs);
      setSaveError('Review the highlighted fields before saving.');
      return;
    }

    setSaving(true);
    try {
      const updated = await replaceAdminEventLabChecklist(eventId, {
        items: drafts.map(toLabChecklistItemInput),
      });
      applyView(updated);
      markLabSynced();
      setSaveSuccess('Pre-event lab checklist saved. Existing attendee check-offs were preserved.');
    } catch (err) {
      const extracted = extractFieldErrors(err);
      if (Object.keys(extracted).length > 0) {
        setFieldErrors(extracted);
      }
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDiscard = () => {
    if (!data) return;
    const resetDrafts = data.readiness.items.map(itemStatToDraft);
    setDrafts(resetDrafts);
    setFieldErrors({});
    setSaveError(null);
    setSaveSuccess(null);
  };

  const handleApplyTemplate = async (templateId: string, mode: ApplyLabTemplateMode) => {
    setTemplateBusy(true);
    setSaveError(null);
    setSaveSuccess(null);
    try {
      const updated = await applyAdminLabChecklistTemplate(eventId, {
        template_id: templateId,
        mode,
      });
      applyView(updated);
      setPickerOpen(false);
      setSaveSuccess(
        mode === 'replace'
          ? 'Template applied (replaced active items).'
          : 'Template steps appended to checklist.',
      );
    } catch (err) {
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      setTemplateBusy(false);
    }
  };

  const handleUpdateTemplate = async (
    templateId: string,
    payload: UpdateLabChecklistTemplateRequest,
  ) => {
    setTemplateBusy(true);
    try {
      const saved = await updateAdminLabChecklistTemplate(templateId, payload);
      setTemplates((prev) => prev.map((t) => (t.id === saved.id ? saved : t)));
      setSaveSuccess(`Updated template "${saved.name}".`);
    } catch (err) {
      setTemplatesError(getFriendlyErrorMessage(err));
    } finally {
      setTemplateBusy(false);
    }
  };

  const handleArchiveTemplate = async (templateId: string) => {
    setTemplateBusy(true);
    try {
      await archiveAdminLabChecklistTemplate(templateId);
      setTemplates((prev) => prev.filter((t) => t.id !== templateId));
      setSaveSuccess('Checklist template archived.');
    } catch (err) {
      setTemplatesError(getFriendlyErrorMessage(err));
    } finally {
      setTemplateBusy(false);
    }
  };

  const handleSaveAsTemplate = async (e: FormEvent) => {
    e.preventDefault();
    if (templateBusy) return;
    const errs: Record<string, string> = {};
    const nameLen = countChars(tplName.trim());
    if (nameLen < 2 || nameLen > 120) {
      errs.name = 'Template name must be between 2 and 120 characters.';
    }
    if (countChars(tplDescription.trim()) > 500) {
      errs.description = 'Description must not exceed 500 characters.';
    }
    const itemErrs = validateChecklistDrafts(drafts, { requireNonEmpty: true });
    Object.assign(errs, itemErrs);

    if (Object.keys(errs).length > 0) {
      setTplModalErrors(errs);
      return;
    }

    setTemplateBusy(true);
    setSaveError(null);
    setSaveSuccess(null);
    try {
      const created = await createAdminLabChecklistTemplate({
        name: tplName.trim(),
        description: tplDescription.trim() || null,
        clone_from_event_id: eventId,
        items: drafts.map(toLabChecklistItemInput),
      });
      setSaveModalOpen(false);
      setTplName('');
      setTplDescription('');
      setTplModalErrors({});
      setSaveSuccess(`Saved reusable template "${created.name}".`);
    } catch (err) {
      const extracted = extractFieldErrors(err);
      if (Object.keys(extracted).length > 0) {
        setTplModalErrors(extracted);
      } else {
        setSaveError(getFriendlyErrorMessage(err));
      }
    } finally {
      setTemplateBusy(false);
    }
  };

  if (loading && !data) {
    return <LoadingState label="Loading lab checklist and readiness stats…" />;
  }

  if (loadError && !data) {
    return (
      <Alert
        tone="destructive"
        action={
          <Button type="button" variant="outline" size="sm" onClick={() => void loadChecklist()}>
            Try again
          </Button>
        }
      >
        {loadError}
      </Alert>
    );
  }

  if (!data) return null;

  const { readiness } = data;
  const confirmed = readiness.confirmed_attendee_count;

  return (
    <div className="ui-flex ui-flex-col ui-gap-6" data-slot="admin-lab-checklist-tab">
      <RemoteUpdateNotice
        visible={hasRemoteLabUpdate}
        message="This lab checklist or participant readiness stats changed elsewhere. Your unsaved draft items were preserved."
        onSyncLatest={() =>
          syncLatestLab(async () => {
            const view = await getAdminEventLabChecklist(eventId);
            applyView(view);
          })
        }
        onDismiss={dismissRemoteLabUpdate}
      />
      <section aria-labelledby={`${baseId}-readiness-heading`} className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <div>
            <h2
              id={`${baseId}-readiness-heading`}
              className="ui-m-0 text-base font-semibold tracking-heading text-text-strong"
            >
              Attendee lab readiness
            </h2>
            <p className="ui-m-0 mt-0.5 ui-text-xs text-text-muted">
              Aggregate completion metrics across confirmed attendees (private progress per member).
            </p>
          </div>
          <Badge tone="neutral">
            {data.total_items} active ({data.required_items} required)
          </Badge>
        </div>

        <div className="lab-readiness-kpi-grid">
          <Card compact>
            <div className="ui-text-xs font-medium text-text-muted">Confirmed attendees</div>
            <div className="mt-1 text-xl font-semibold text-text-strong">{confirmed}</div>
          </Card>
          <Card compact>
            <div className="ui-text-xs font-medium text-text-muted">Fully ready</div>
            <div className="mt-1 text-xl font-semibold text-text-strong">
              {readiness.fully_ready_count}{' '}
              <span className="ui-text-sm font-normal text-text-muted">
                ({readiness.fully_ready_pct}%)
              </span>
            </div>
          </Card>
          <Card compact>
            <div className="ui-text-xs font-medium text-text-muted">In progress</div>
            <div className="mt-1 text-xl font-semibold text-text-strong">
              {readiness.started_count}
            </div>
          </Card>
          <Card compact>
            <div className="ui-text-xs font-medium text-text-muted">Not started</div>
            <div className="mt-1 text-xl font-semibold text-text-strong">
              {readiness.not_started_count}
            </div>
          </Card>
        </div>

        {readiness.items.length > 0 ? (
          <Card compact className="ui-flex ui-flex-col ui-gap-3">
            <h3 className="ui-m-0 ui-text-sm font-semibold text-text-strong">
              Completion by setup step
            </h3>
            <ul className="ui-m-0 grid list-none gap-3 p-0">
              {readiness.items.map((item) => {
                const progressId = `${baseId}-stat-${item.id}`;
                const catMeta = getLabChecklistCategoryMeta(item.category);
                return (
                  <li key={item.id} className="ui-flex ui-flex-col ui-gap-1.5">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                      <label htmlFor={progressId} className="ui-text-sm font-medium text-text-strong">
                        {item.title}{' '}
                        <span className="ui-text-xs font-normal text-text-muted">
                          ({catMeta.label} · {item.is_required ? 'Required' : 'Optional'})
                        </span>
                      </label>
                      <span className="ui-text-xs font-medium text-text-muted">
                        {item.completed_count} / {confirmed} ({item.completed_pct}%)
                      </span>
                    </div>
                    <progress
                      id={progressId}
                      className="lab-progress-bar lab-progress-bar--compact"
                      value={item.completed_count}
                      max={Math.max(1, confirmed)}
                      data-complete={confirmed > 0 && item.completed_pct >= 100 ? 'true' : undefined}
                    />
                  </li>
                );
              })}
            </ul>
          </Card>
        ) : null}
      </section>

      <section aria-labelledby={`${baseId}-editor-heading`} className="ui-flex ui-flex-col ui-gap-3">
        <div>
          <h2
            id={`${baseId}-editor-heading`}
            className="ui-m-0 text-base font-semibold tracking-heading text-text-strong"
          >
            Pre-event lab checklist steps
          </h2>
          <p className="ui-m-0 mt-0.5 ui-text-xs text-text-muted">
            Setup steps for confirmed attendees before workshop day. Editing existing items preserves
            attendees’ completed check-offs.
          </p>
        </div>

        {eventStatus === 'cancelled' || eventStatus === 'completed' ? (
          <Alert tone="info">
            This event is {eventStatus}. You can still update notes or save templates, though attendee
            progress checkboxes are read-only.
          </Alert>
        ) : null}

        {saveError ? <Alert tone="destructive">{saveError}</Alert> : null}
        {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}

        <form onSubmit={(e) => void handleSaveEventChecklist(e)} className="ui-flex ui-flex-col ui-gap-4">
          <ChecklistTemplateEditor
            items={drafts}
            onChange={setDrafts}
            fieldErrors={fieldErrors}
            disabled={saving}
            toolbarExtras={
              <>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving}
                  onClick={openPicker}
                >
                  <FolderKanban size={16} aria-hidden="true" />
                  Apply template
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving || drafts.length === 0}
                  onClick={() => {
                    setTplModalErrors({});
                    setSaveModalOpen(true);
                  }}
                >
                  <BookmarkPlus size={16} aria-hidden="true" />
                  Save as template
                </Button>
              </>
            }
          />

          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-end ui-gap-3">
            {hasUnsavedChanges ? (
              <Button type="button" variant="outline" disabled={saving} onClick={handleDiscard}>
                <RotateCcw size={16} aria-hidden="true" />
                Discard changes
              </Button>
            ) : null}
            <Button type="submit" variant="primary" loading={saving}>
              <Save size={16} aria-hidden="true" />
              Save lab checklist
            </Button>
          </div>
        </form>
      </section>

      <LabTemplatePickerModal
        open={pickerOpen}
        isGlobalAdmin={isGlobalAdmin}
        templates={templates}
        loading={templatesLoading}
        error={templatesError}
        busy={templateBusy}
        hasExistingEventItems={data.total_items > 0}
        onClose={() => setPickerOpen(false)}
        onReload={() => void loadTemplates()}
        onApplyTemplate={handleApplyTemplate}
        onUpdateTemplate={handleUpdateTemplate}
        onArchiveTemplate={handleArchiveTemplate}
      />

      <Modal
        open={saveModalOpen}
        title="Save checklist as reusable template"
        size="md"
        onClose={() => setSaveModalOpen(false)}
        footer={
          <>
            <Button
              type="button"
              variant="outline"
              disabled={templateBusy}
              onClick={() => setSaveModalOpen(false)}
            >
              Cancel
            </Button>
            <Button type="submit" form={saveModalFormId} loading={templateBusy}>
              Save template
            </Button>
          </>
        }
      >
        <form
          id={saveModalFormId}
          onSubmit={(e) => void handleSaveAsTemplate(e)}
          className="ui-flex ui-flex-col ui-gap-4"
        >
          {tplModalErrors.items ? (
            <Alert tone="destructive">{tplModalErrors.items}</Alert>
          ) : null}
          <TextInput
            id={`${saveModalFormId}-name`}
            label="Template name"
            required
            maxLength={120}
            placeholder="e.g., AWS Serverless Workshop Prerequisites"
            value={tplName}
            disabled={templateBusy}
            error={tplModalErrors.name}
            onChange={(e) => setTplName(e.target.value)}
          />
          <TextareaField
            id={`${saveModalFormId}-desc`}
            label="Description (optional)"
            rows={2}
            maxLength={500}
            placeholder="CLI tools, sandbox AWS account, and repo clone steps."
            value={tplDescription}
            disabled={templateBusy}
            error={tplModalErrors.description}
            onChange={(e) => setTplDescription(e.target.value)}
          />
        </form>
      </Modal>
    </div>
  );
}
