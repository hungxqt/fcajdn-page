import { useId, useState, type FormEvent } from 'react';
import { Archive, Check, Pencil } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { ChecklistTemplateEditor } from '../checklists/ChecklistTemplateEditor';
import {
  toLabChecklistItemInput,
  validateChecklistDrafts,
  type ChecklistEditorItemDraft,
} from '../checklists/checklistDraftUtils';
import { getLabChecklistCategoryMeta } from '../checklists/labCategories';
import { countChars } from '../../lib/validation';
import type {
  ApplyLabTemplateMode,
  LabChecklistTemplateView,
  UpdateLabChecklistTemplateRequest,
} from '../../types/api';

function templateToDrafts(tpl: LabChecklistTemplateView): ChecklistEditorItemDraft[] {
  return tpl.items.map((item) => ({
    key: `tpl-item-${item.id}`,
    id: item.id,
    title: item.title,
    description: item.description ?? '',
    category: item.category,
    resource_url: item.resource_url ?? '',
    resource_label: item.resource_label ?? '',
    estimated_minutes: item.estimated_minutes != null ? String(item.estimated_minutes) : '',
    is_required: item.is_required,
  }));
}

export interface LabTemplatePickerModalProps {
  open: boolean;
  isGlobalAdmin: boolean;
  templates: LabChecklistTemplateView[];
  loading: boolean;
  error: string | null;
  busy: boolean;
  hasExistingEventItems: boolean;
  onClose: () => void;
  onReload: () => void;
  onApplyTemplate: (templateId: string, mode: ApplyLabTemplateMode) => Promise<void>;
  onUpdateTemplate: (
    templateId: string,
    payload: UpdateLabChecklistTemplateRequest,
  ) => Promise<void>;
  onArchiveTemplate: (templateId: string) => Promise<void>;
}

/**
 * Reusable modal letting organizers browse, apply (`append` or `replace`), edit, or archive
 * saved pre-event lab checklist templates.
 */
export function LabTemplatePickerModal({
  open,
  isGlobalAdmin,
  templates,
  loading,
  error,
  busy,
  hasExistingEventItems,
  onClose,
  onReload,
  onApplyTemplate,
  onUpdateTemplate,
  onArchiveTemplate,
}: LabTemplatePickerModalProps) {
  const [editingTemplate, setEditingTemplate] = useState<LabChecklistTemplateView | null>(null);
  const [editName, setEditName] = useState('');
  const [editDescription, setEditDescription] = useState('');
  const [editItems, setEditItems] = useState<ChecklistEditorItemDraft[]>([]);
  const [editErrors, setEditErrors] = useState<Record<string, string>>({});
  const [archiveTarget, setArchiveTarget] = useState<LabChecklistTemplateView | null>(null);
  const formId = useId();

  const startEdit = (tpl: LabChecklistTemplateView) => {
    setEditingTemplate(tpl);
    setEditName(tpl.name);
    setEditDescription(tpl.description ?? '');
    setEditItems(templateToDrafts(tpl));
    setEditErrors({});
  };

  const handleClose = () => {
    setEditingTemplate(null);
    setArchiveTarget(null);
    setEditErrors({});
    onClose();
  };

  const handleSaveTemplateEdit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editingTemplate || busy) return;
    const errs = validateChecklistDrafts(editItems, { requireNonEmpty: true });
    const nameLen = countChars(editName.trim());
    if (nameLen < 2 || nameLen > 120) {
      errs.name = 'Template name must be between 2 and 120 characters.';
    }
    if (countChars(editDescription.trim()) > 500) {
      errs.description = 'Description must not exceed 500 characters.';
    }
    if (Object.keys(errs).length > 0) {
      setEditErrors(errs);
      return;
    }

    await onUpdateTemplate(editingTemplate.id, {
      name: editName.trim(),
      description: editDescription.trim() || null,
      items: editItems.map(toLabChecklistItemInput),
    });
    setEditingTemplate(null);
  };

  return (
    <>
      <Modal
        open={open}
        title={
          editingTemplate
            ? `Edit template: ${editingTemplate.name}`
            : 'Reusable lab checklist templates'
        }
        size="lg"
        onClose={handleClose}
        footer={
          editingTemplate ? (
            <>
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={() => setEditingTemplate(null)}
              >
                Back to list
              </Button>
              <Button type="submit" form={formId} loading={busy}>
                Save template changes
              </Button>
            </>
          ) : (
            <Button type="button" variant="outline" onClick={handleClose}>
              Close
            </Button>
          )
        }
      >
        {editingTemplate ? (
          <form id={formId} onSubmit={(e) => void handleSaveTemplateEdit(e)} className="ui-flex ui-flex-col ui-gap-4">
            <TextInput
              id={`${formId}-name`}
              label="Template name"
              required
              maxLength={120}
              value={editName}
              disabled={busy}
              error={editErrors.name}
              onChange={(e) => setEditName(e.target.value)}
            />
            <TextareaField
              id={`${formId}-desc`}
              label="Template description (optional)"
              rows={2}
              maxLength={500}
              value={editDescription}
              disabled={busy}
              error={editErrors.description}
              onChange={(e) => setEditDescription(e.target.value)}
            />
            <ChecklistTemplateEditor
              items={editItems}
              onChange={setEditItems}
              fieldErrors={editErrors}
              disabled={busy}
            />
          </form>
        ) : loading ? (
          <LoadingState label="Loading lab checklist templates…" />
        ) : error ? (
          <Alert
            tone="destructive"
            action={
              <Button type="button" variant="outline" size="sm" onClick={onReload}>
                Retry
              </Button>
            }
          >
            {error}
          </Alert>
        ) : templates.length === 0 ? (
          <EmptyState
            title="No reusable templates yet"
            description="Build your event checklist first, then click Save as template to reuse it across future workshops."
          />
        ) : (
          <div className="ui-flex ui-flex-col ui-gap-3">
            {templates.map((tpl) => (
              <Card key={tpl.id} compact className="ui-flex ui-flex-col ui-gap-3">
                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                  <div className="min-w-0 flex-1 ui-flex ui-flex-col ui-gap-1">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <h3 className="ui-m-0 ui-text-sm font-semibold text-text-strong">
                        {tpl.name}
                      </h3>
                      <Badge tone="neutral">{tpl.item_count} steps</Badge>
                    </div>
                    {tpl.description ? (
                      <p className="ui-m-0 ui-text-xs text-text-muted">{tpl.description}</p>
                    ) : null}
                  </div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onClick={() => startEdit(tpl)}
                    >
                      <Pencil size={14} aria-hidden="true" />
                      Edit
                    </Button>
                    {isGlobalAdmin ? (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy}
                        onClick={() => setArchiveTarget(tpl)}
                      >
                        <Archive size={14} aria-hidden="true" />
                        Archive
                      </Button>
                    ) : null}
                  </div>
                </div>

                <ul className="ui-m-0 grid list-none gap-1 rounded-sm bg-surface-muted/50 p-2.5 ui-text-xs text-text-muted">
                  {tpl.items.slice(0, 4).map((item) => {
                    const meta = getLabChecklistCategoryMeta(item.category);
                    return (
                      <li key={item.id} className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                        <span className="truncate font-medium text-text-default">{item.title}</span>
                        <span className="shrink-0">
                          {meta.label} · {item.is_required ? 'Required' : 'Optional'}
                        </span>
                      </li>
                    );
                  })}
                  {tpl.items.length > 4 ? (
                    <li className="text-text-subtle">+{tpl.items.length - 4} more step(s)</li>
                  ) : null}
                </ul>

                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  {hasExistingEventItems ? (
                    <>
                      <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        loading={busy}
                        onClick={() => void onApplyTemplate(tpl.id, 'append')}
                      >
                        <Check size={14} aria-hidden="true" />
                        Append to event
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        loading={busy}
                        onClick={() => void onApplyTemplate(tpl.id, 'replace')}
                      >
                        Replace current items
                      </Button>
                    </>
                  ) : (
                    <Button
                      type="button"
                      variant="primary"
                      size="sm"
                      loading={busy}
                      onClick={() => void onApplyTemplate(tpl.id, 'replace')}
                    >
                      <Check size={14} aria-hidden="true" />
                      Apply template
                    </Button>
                  )}
                </div>
              </Card>
            ))}
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        title="Archive checklist template?"
        description={
          archiveTarget
            ? `Archiving "${archiveTarget.name}" hides it from template pickers. Existing events that applied it are unaffected.`
            : ''
        }
        confirmLabel="Archive template"
        destructive
        busy={busy}
        onCancel={() => setArchiveTarget(null)}
        onConfirm={() => {
          if (!archiveTarget) return;
          const targetId = archiveTarget.id;
          setArchiveTarget(null);
          void onArchiveTemplate(targetId);
        }}
      />
    </>
  );
}
