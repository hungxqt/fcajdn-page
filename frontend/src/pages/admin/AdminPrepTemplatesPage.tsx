import { useCallback, useEffect, useId, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import {
  Archive,
  ArchiveRestore,
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  Copy,
  Pencil,
  Plus,
  Trash2,
} from 'lucide-react';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Input } from '../../components/ui/Input';
import { SelectField, TextInput, TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import {
  archivePrepTemplate,
  createPrepTemplate,
  getPrepTemplate,
  listPrepTemplates,
  updatePrepTemplate,
} from '../../lib/eventPrepApi';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import {
  PREP_CATEGORIES,
  PREP_CATEGORY_META,
  formatPrepOffsetLabel,
} from '../../lib/prepCategories';
import { countChars } from '../../lib/validation';
import type {
  PrepCategory,
  PrepTemplateDetailView,
  PrepTemplateItemInput,
  PrepTemplateSummaryView,
} from '../../types/api';

interface DraftTemplateItem {
  key: string;
  category: PrepCategory;
  title: string;
  notes: string;
  dueOffsetDays: string;
}

function makeDraftKey(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 9)}`;
}

function emptyDraftItem(): DraftTemplateItem {
  return {
    key: makeDraftKey('item'),
    category: 'venue',
    title: '',
    notes: '',
    dueOffsetDays: '-7',
  };
}

function toDraftItems(detail: PrepTemplateDetailView): DraftTemplateItem[] {
  return detail.items.map((item) => ({
    key: item.id || makeDraftKey('item'),
    category: item.category,
    title: item.title,
    notes: item.notes ?? '',
    dueOffsetDays:
      item.due_offset_days === null || item.due_offset_days === undefined
        ? ''
        : String(item.due_offset_days),
  }));
}

export function AdminPrepTemplatesPage() {
  const showArchivedId = useId();
  const modalFormId = useId();
  const nameId = useId();
  const descId = useId();

  const [templates, setTemplates] = useState<PrepTemplateSummaryView[]>([]);
  const [includeArchived, setIncludeArchived] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState('');

  const [editorState, setEditorState] = useState<
    | { open: false }
    | {
        open: true;
        mode: 'create' | 'edit' | 'duplicate';
        templateId?: string;
        name: string;
        description: string;
        items: DraftTemplateItem[];
      }
  >({ open: false });

  const [loadingEditorId, setLoadingEditorId] = useState<string | null>(null);
  const [archivingId, setArchivingId] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const hasLoadedRef = useRef(false);

  const loadTemplates = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && hasLoadedRef.current;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await listPrepTemplates({
          include_archived: includeArchived,
          signal,
        });
        if (!signal?.aborted) {
          setTemplates(res.templates);
          setLoadError(null);
          hasLoadedRef.current = true;
        }
      } catch (err) {
        if (!signal?.aborted && !skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [includeArchived],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadTemplates(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadTemplates]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:prep_templates'],
    onEvent: () => void loadTemplates(undefined, true),
    onResync: () => void loadTemplates(undefined, true),
  });

  const openCreateModal = () => {
    setFormError(null);
    setFieldErrors({});
    setEditorState({
      open: true,
      mode: 'create',
      name: '',
      description: '',
      items: [emptyDraftItem()],
    });
  };

  const openFromExisting = async (templateId: string, mode: 'edit' | 'duplicate') => {
    setActionError(null);
    setLoadingEditorId(templateId);
    try {
      const detail = await getPrepTemplate(templateId);
      setFormError(null);
      setFieldErrors({});
      setEditorState({
        open: true,
        mode,
        templateId: mode === 'edit' ? detail.id : undefined,
        name: mode === 'duplicate' ? `${detail.name} (Copy)`.slice(0, 120) : detail.name,
        description: detail.description ?? '',
        items: detail.items.length > 0 ? toDraftItems(detail) : [emptyDraftItem()],
      });
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setLoadingEditorId(null);
    }
  };

  const handleArchiveToggle = async (tpl: PrepTemplateSummaryView) => {
    setActionError(null);
    setArchivingId(tpl.id);
    try {
      const updated = await archivePrepTemplate(tpl.id, { is_archived: !tpl.is_archived });
      setAnnouncement(
        updated.is_archived
          ? `Archived template ${updated.name}.`
          : `Restored template ${updated.name}.`,
      );
      await loadTemplates();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setArchivingId(null);
    }
  };

  const handleSaveEditor = async (e: FormEvent) => {
    e.preventDefault();
    if (!editorState.open || saving) return;

    const trimmedName = editorState.name.trim();
    const trimmedDesc = editorState.description.trim();
    const errs: Record<string, string> = {};

    const nameLen = countChars(trimmedName);
    if (nameLen < 2 || nameLen > 120) {
      errs.name = 'Template name must be between 2 and 120 characters.';
    }
    if (trimmedDesc && countChars(trimmedDesc) > 500) {
      errs.description = 'Description must be 500 characters or fewer.';
    }
    if (editorState.items.length > 100) {
      errs.items = 'Templates may contain at most 100 items.';
    }

    const parsedItems: PrepTemplateItemInput[] = [];
    editorState.items.forEach((item, idx) => {
      const itemTitle = item.title.trim();
      const itemNotes = item.notes.trim();
      if (countChars(itemTitle) < 3 || countChars(itemTitle) > 160) {
        errs[`item-${idx}-title`] = `Item #${idx + 1}: title must be between 3 and 160 characters.`;
      }
      if (itemNotes && countChars(itemNotes) > 600) {
        errs[`item-${idx}-notes`] = `Item #${idx + 1}: notes must be 600 characters or fewer.`;
      }
      let offsetVal: number | null = null;
      if (item.dueOffsetDays.trim() !== '') {
        const num = Number(item.dueOffsetDays.trim());
        if (!Number.isInteger(num) || num < -180 || num > 60) {
          errs[`item-${idx}-offset`] =
            `Item #${idx + 1}: offset days must be an integer between -180 and 60.`;
        } else {
          offsetVal = num;
        }
      }
      parsedItems.push({
        category: item.category,
        title: itemTitle,
        notes: itemNotes || null,
        due_offset_days: offsetVal,
        display_order: idx * 10,
      });
    });

    if (Object.keys(errs).length > 0) {
      setFieldErrors(errs);
      setFormError(Object.values(errs)[0] ?? 'Check highlighted fields.');
      return;
    }

    setSaving(true);
    setFormError(null);
    setFieldErrors({});
    try {
      const payload = {
        name: trimmedName,
        description: trimmedDesc || null,
        items: parsedItems,
      };
      const saved =
        editorState.mode === 'edit' && editorState.templateId
          ? await updatePrepTemplate(editorState.templateId, payload)
          : await createPrepTemplate(payload);
      setAnnouncement(
        editorState.mode === 'edit'
          ? `Updated template ${saved.name}.`
          : `Created template ${saved.name}.`,
      );
      setEditorState({ open: false });
      await loadTemplates();
    } catch (err) {
      const srv = extractFieldErrors(err);
      if (Object.keys(srv).length > 0) {
        setFieldErrors(srv);
      }
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const activeCount = useMemo(
    () => templates.filter((t) => !t.is_archived).length,
    [templates],
  );

  return (
    <AdminPage>
      <div role="status" aria-live="polite" className="sr-only">
        {announcement}
      </div>

      <AdminPageHeader
        title="Prep checklist templates"
        description="Reusable internal organizer task blueprints with relative due-date offsets (-180 to +60 days)."
        meta={<Badge tone="neutral">{activeCount} active</Badge>}
        actions={
          <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
            <Button asChild variant="outline" size="sm">
              <Link to="/admin/events">
                <ArrowLeft size={14} aria-hidden="true" />
                Back to events
              </Link>
            </Button>
            <Button type="button" size="sm" onClick={openCreateModal}>
              <Plus size={14} aria-hidden="true" />
              New template
            </Button>
          </div>
        }
      />

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card compact>
        <div className="ui-flex ui-items-center ui-gap-2">
          <input
            type="checkbox"
            id={showArchivedId}
            className="size-5 min-w-5 shrink-0 cursor-pointer accent-action-primary"
            checked={includeArchived}
            onChange={(e) => setIncludeArchived(e.target.checked)}
          />
          <label htmlFor={showArchivedId} className="text-sm font-medium cursor-pointer">
            Include archived templates
          </label>
        </div>
      </Card>

      {loading ? (
        <LoadingState label="Loading prep checklist templates…" />
      ) : loadError ? (
        <Alert tone="destructive" title="Could not load prep templates">
          {loadError}
        </Alert>
      ) : templates.length === 0 ? (
        <EmptyState
          title="No prep checklist templates"
          description="Create a reusable template so organizers can scaffold event prep tasks in one click."
          action={
            <Button type="button" onClick={openCreateModal}>
              <Plus size={14} aria-hidden="true" />
              Create prep template
            </Button>
          }
        />
      ) : (
        <ul className="m-0 flex flex-col gap-3 p-0 list-none">
          {templates.map((tpl) => (
            <li key={tpl.id}>
              <Card>
                <div className="ui-flex ui-flex-col ui-gap-3 md:flex-row md:items-center md:justify-between">
                  <div className="min-w-0 flex-1 ui-flex-col ui-gap-1">
                    <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
                      <h2 className="m-0 text-base font-semibold text-text-strong">{tpl.name}</h2>
                      <Badge tone="outline">
                        {tpl.item_count} {tpl.item_count === 1 ? 'task' : 'tasks'}
                      </Badge>
                      {tpl.is_archived ? <Badge tone="neutral">Archived</Badge> : null}
                    </div>
                    {tpl.description ? (
                      <p className="m-0 text-sm text-text-muted">{tpl.description}</p>
                    ) : null}
                    <p className="m-0 text-xs text-text-muted">
                      Updated {formatEventDateTime(tpl.updated_at)}
                    </p>
                  </div>

                  <div className="ui-flex ui-items-center ui-gap-2 flex-wrap shrink-0">
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      disabled={loadingEditorId === tpl.id}
                      onClick={() => void openFromExisting(tpl.id, 'edit')}
                    >
                      <Pencil size={14} aria-hidden="true" />
                      Edit
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={loadingEditorId === tpl.id}
                      onClick={() => void openFromExisting(tpl.id, 'duplicate')}
                    >
                      <Copy size={14} aria-hidden="true" />
                      Duplicate
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      loading={archivingId === tpl.id}
                      onClick={() => void handleArchiveToggle(tpl)}
                    >
                      {tpl.is_archived ? (
                        <>
                          <ArchiveRestore size={14} aria-hidden="true" />
                          Restore
                        </>
                      ) : (
                        <>
                          <Archive size={14} aria-hidden="true" />
                          Archive
                        </>
                      )}
                    </Button>
                  </div>
                </div>
              </Card>
            </li>
          ))}
        </ul>
      )}

      <Modal
        open={editorState.open}
        title={
          editorState.open
            ? editorState.mode === 'edit'
              ? 'Edit prep template'
              : editorState.mode === 'duplicate'
                ? 'Duplicate prep template'
                : 'New prep template'
            : 'Prep template'
        }
        size="lg"
        onClose={() => !saving && setEditorState({ open: false })}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={saving}
              onClick={() => setEditorState({ open: false })}
            >
              Cancel
            </Button>
            <Button type="submit" form={modalFormId} loading={saving}>
              Save template
            </Button>
          </>
        }
      >
        {editorState.open ? (
          <form id={modalFormId} className="form-stack" onSubmit={handleSaveEditor} noValidate>
            {formError ? <Alert tone="destructive">{formError}</Alert> : null}

            <TextInput
              id={nameId}
              name="name"
              label="Template name"
              required
              autoFocus
              maxLength={120}
              disabled={saving}
              value={editorState.name}
              error={fieldErrors.name}
              onChange={(e) => {
                const val = e.target.value;
                setEditorState((prev) => (prev.open ? { ...prev, name: val } : prev));
                if (fieldErrors.name) {
                  setFieldErrors((prev) => ({ ...prev, name: '' }));
                }
              }}
            />

            <TextareaField
              id={descId}
              name="description"
              label="Description (optional)"
              rows={2}
              maxLength={500}
              disabled={saving}
              value={editorState.description}
              error={fieldErrors.description}
              onChange={(e) => {
                const val = e.target.value;
                setEditorState((prev) => (prev.open ? { ...prev, description: val } : prev));
              }}
            />

            <div className="ui-flex-col ui-gap-3">
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-2 flex-wrap">
                <span className="text-sm font-semibold text-text-strong">
                  Template tasks ({editorState.items.length}/100)
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving || editorState.items.length >= 100}
                  onClick={() =>
                    setEditorState((prev) =>
                      prev.open ? { ...prev, items: [...prev.items, emptyDraftItem()] } : prev,
                    )
                  }
                >
                  <Plus size={14} aria-hidden="true" />
                  Add item
                </Button>
              </div>

              <ul className="m-0 flex max-h-96 flex-col gap-3 overflow-y-auto p-0 list-none">
                {editorState.items.map((item, idx) => {
                  const catInputId = `${modalFormId}-cat-${idx}`;
                  const titleInputId = `${modalFormId}-title-${idx}`;
                  const offsetInputId = `${modalFormId}-offset-${idx}`;
                  const notesInputId = `${modalFormId}-notes-${idx}`;
                  const parsedOffset =
                    item.dueOffsetDays.trim() === '' ? null : Number(item.dueOffsetDays.trim());

                  return (
                    <li
                      key={item.key}
                      className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3"
                    >
                      <div className="ui-flex-col ui-gap-2">
                        <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                          <span className="text-xs font-semibold text-text-muted">
                            Item #{idx + 1}
                          </span>
                          <div className="ui-flex ui-items-center ui-gap-1">
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              aria-label={`Move item ${idx + 1} up`}
                              disabled={saving || idx === 0}
                              onClick={() =>
                                setEditorState((prev) => {
                                  if (!prev.open || idx === 0) return prev;
                                  const next = [...prev.items];
                                  [next[idx - 1], next[idx]] = [next[idx], next[idx - 1]];
                                  return { ...prev, items: next };
                                })
                              }
                            >
                              <ArrowUp size={14} aria-hidden="true" />
                            </Button>
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              aria-label={`Move item ${idx + 1} down`}
                              disabled={saving || idx === editorState.items.length - 1}
                              onClick={() =>
                                setEditorState((prev) => {
                                  if (!prev.open || idx >= prev.items.length - 1) return prev;
                                  const next = [...prev.items];
                                  [next[idx], next[idx + 1]] = [next[idx + 1], next[idx]];
                                  return { ...prev, items: next };
                                })
                              }
                            >
                              <ArrowDown size={14} aria-hidden="true" />
                            </Button>
                            <Button
                              type="button"
                              variant="destructive-outline"
                              size="sm"
                              aria-label={`Remove item ${idx + 1}`}
                              disabled={saving}
                              onClick={() =>
                                setEditorState((prev) =>
                                  prev.open
                                    ? {
                                        ...prev,
                                        items: prev.items.filter((_, i) => i !== idx),
                                      }
                                    : prev,
                                )
                              }
                            >
                              <Trash2 size={14} aria-hidden="true" />
                            </Button>
                          </div>
                        </div>

                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                          <SelectField
                            id={catInputId}
                            label="Category"
                            value={item.category}
                            disabled={saving}
                            onChange={(e) => {
                              const category = e.target.value as PrepCategory;
                              setEditorState((prev) => {
                                if (!prev.open) return prev;
                                const next = [...prev.items];
                                next[idx] = { ...next[idx], category };
                                return { ...prev, items: next };
                              });
                            }}
                          >
                            {PREP_CATEGORIES.map((cat) => (
                              <option key={cat} value={cat}>
                                {PREP_CATEGORY_META[cat].label}
                              </option>
                            ))}
                          </SelectField>

                          <div className="ui-flex-col ui-gap-1">
                            <label
                              htmlFor={offsetInputId}
                              className="text-sm font-medium text-text-strong"
                            >
                              Due offset (days relative to start)
                            </label>
                            <div className="ui-flex ui-items-center ui-gap-2">
                              <Input
                                id={offsetInputId}
                                type="number"
                                min={-180}
                                max={60}
                                step={1}
                                disabled={saving}
                                value={item.dueOffsetDays}
                                aria-invalid={fieldErrors[`item-${idx}-offset`] ? true : false}
                                onChange={(e) => {
                                  const dueOffsetDays = e.target.value;
                                  setEditorState((prev) => {
                                    if (!prev.open) return prev;
                                    const next = [...prev.items];
                                    next[idx] = { ...next[idx], dueOffsetDays };
                                    return { ...prev, items: next };
                                  });
                                }}
                              />
                              <span className="text-xs text-text-muted shrink-0">
                                {Number.isInteger(parsedOffset)
                                  ? formatPrepOffsetLabel(parsedOffset)
                                  : 'No offset'}
                              </span>
                            </div>
                          </div>
                        </div>

                        <TextInput
                          id={titleInputId}
                          label="Title"
                          required
                          maxLength={160}
                          disabled={saving}
                          value={item.title}
                          error={fieldErrors[`item-${idx}-title`]}
                          onChange={(e) => {
                            const title = e.target.value;
                            setEditorState((prev) => {
                              if (!prev.open) return prev;
                              const next = [...prev.items];
                              next[idx] = { ...next[idx], title };
                              return { ...prev, items: next };
                            });
                          }}
                        />

                        <TextareaField
                          id={notesInputId}
                          label="Notes (optional)"
                          rows={2}
                          maxLength={600}
                          disabled={saving}
                          value={item.notes}
                          error={fieldErrors[`item-${idx}-notes`]}
                          onChange={(e) => {
                            const notes = e.target.value;
                            setEditorState((prev) => {
                              if (!prev.open) return prev;
                              const next = [...prev.items];
                              next[idx] = { ...next[idx], notes };
                              return { ...prev, items: next };
                            });
                          }}
                        />
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          </form>
        ) : null}
      </Modal>
    </AdminPage>
  );
}
