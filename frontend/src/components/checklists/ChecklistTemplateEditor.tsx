import { useId, useRef, type ReactNode } from 'react';
import { ArrowDown, ArrowUp, Plus, Trash2 } from 'lucide-react';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { EmptyState } from '../ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../ui/FormFields';
import {
  CHECKLIST_DESCRIPTION_MAX_CHARS,
  CHECKLIST_MAX_ITEMS,
  CHECKLIST_MINUTES_MAX,
  CHECKLIST_MINUTES_MIN,
  CHECKLIST_RESOURCE_LABEL_MAX_CHARS,
  CHECKLIST_RESOURCE_URL_MAX_CHARS,
  CHECKLIST_TITLE_MAX_CHARS,
  createEmptyChecklistDraft,
  type ChecklistEditorItemDraft,
} from './checklistDraftUtils';
import {
  LAB_CHECKLIST_CATEGORY_OPTIONS,
  type ChecklistCategoryOption,
} from './labCategories';

export interface ChecklistTemplateEditorProps {
  items: ChecklistEditorItemDraft[];
  onChange: (nextItems: ChecklistEditorItemDraft[]) => void;
  categoryOptions?: ChecklistCategoryOption[];
  maxItems?: number;
  disabled?: boolean;
  fieldErrors?: Record<string, string>;
  showEstimatedMinutes?: boolean;
  showResourceFields?: boolean;
  showRequiredToggle?: boolean;
  toolbarExtras?: ReactNode;
  addButtonLabel?: string;
  emptyTitle?: string;
  emptyDescription?: string;
}

/**
 * Reusable ordered checklist item editor shared across Pre-Event Lab Checklists (`P2-F03`)
 * and Organizer Event Prep Checklists (`P3-F04`). Uses static CSS/utility classes only.
 */
export function ChecklistTemplateEditor({
  items,
  onChange,
  categoryOptions = LAB_CHECKLIST_CATEGORY_OPTIONS,
  maxItems = CHECKLIST_MAX_ITEMS,
  disabled = false,
  fieldErrors = {},
  showEstimatedMinutes = true,
  showResourceFields = true,
  showRequiredToggle = true,
  toolbarExtras,
  addButtonLabel = 'Add step',
  emptyTitle = 'No checklist steps yet',
  emptyDescription = 'Add setup steps below or apply a reusable template to give attendees clear pre-event instructions.',
}: ChecklistTemplateEditorProps) {
  const nextTempIdRef = useRef(1);
  const instanceId = useId();
  const defaultCategory = categoryOptions[0]?.value ?? 'other';

  const handleAdd = () => {
    if (disabled || items.length >= maxItems) return;
    const key = `checklist-draft-${instanceId}-${nextTempIdRef.current++}`;
    onChange([...items, createEmptyChecklistDraft(key, defaultCategory)]);
  };

  const handleUpdate = (index: number, patch: Partial<ChecklistEditorItemDraft>) => {
    if (disabled) return;
    onChange(items.map((item, idx) => (idx === index ? { ...item, ...patch } : item)));
  };

  const handleMove = (index: number, delta: -1 | 1) => {
    if (disabled) return;
    const targetIndex = index + delta;
    if (targetIndex < 0 || targetIndex >= items.length) return;
    const copy = [...items];
    const [moved] = copy.splice(index, 1);
    copy.splice(targetIndex, 0, moved);
    onChange(copy);
  };

  const handleRemove = (index: number) => {
    if (disabled) return;
    onChange(items.filter((_, idx) => idx !== index));
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-4" data-slot="checklist-template-editor">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={handleAdd}
            disabled={disabled || items.length >= maxItems}
          >
            <Plus className="size-ext-16" aria-hidden="true" />
            {addButtonLabel} ({items.length}/{maxItems})
          </Button>
          {toolbarExtras}
        </div>
        {fieldErrors.items ? (
          <span role="alert" className="ui-text-xs font-medium text-status-error-text">
            {fieldErrors.items}
          </span>
        ) : null}
      </div>

      {items.length === 0 ? (
        <EmptyState title={emptyTitle} description={emptyDescription} />
      ) : (
        <ol className="ui-flex ui-flex-col ui-gap-4 ui-m-0 list-none p-0">
          {items.map((item, idx) => {
            const titleId = `${instanceId}-item-${idx}-title`;
            const catId = `${instanceId}-item-${idx}-category`;
            const minsId = `${instanceId}-item-${idx}-mins`;
            const reqId = `${instanceId}-item-${idx}-required`;
            const urlId = `${instanceId}-item-${idx}-url`;
            const labelId = `${instanceId}-item-${idx}-url-label`;
            const descId = `${instanceId}-item-${idx}-desc`;

            return (
              <li key={item.key}>
                <Card compact className="ui-flex ui-flex-col ui-gap-4">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                    <div className="ui-flex ui-items-center ui-gap-2">
                      <Badge tone="neutral">Step {idx + 1}</Badge>
                      {item.id ? (
                        <Badge tone="outline">Saved</Badge>
                      ) : (
                        <Badge tone="outline">New</Badge>
                      )}
                    </div>
                    <div className="ui-flex ui-items-center ui-gap-2">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-label={`Move step ${idx + 1} up`}
                        disabled={disabled || idx === 0}
                        onClick={() => handleMove(idx, -1)}
                      >
                        <ArrowUp className="size-ext-16" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-label={`Move step ${idx + 1} down`}
                        disabled={disabled || idx === items.length - 1}
                        onClick={() => handleMove(idx, 1)}
                      >
                        <ArrowDown className="size-ext-16" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-label={`Remove step ${idx + 1}`}
                        disabled={disabled}
                        onClick={() => handleRemove(idx)}
                      >
                        <Trash2 className="size-ext-16 text-status-error-text" aria-hidden="true" />
                      </Button>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 gap-3 md:grid-cols-12">
                    <div className="md:col-span-6">
                      <TextInput
                        id={titleId}
                        label="Step title"
                        required
                        maxLength={CHECKLIST_TITLE_MAX_CHARS}
                        placeholder="e.g., Install AWS CLI v2 and configure SSO"
                        value={item.title}
                        disabled={disabled}
                        error={fieldErrors[`items.${idx}.title`]}
                        onChange={(e) => handleUpdate(idx, { title: e.target.value })}
                      />
                    </div>
                    <div className="md:col-span-4">
                      <SelectField
                        id={catId}
                        label="Category"
                        value={item.category}
                        disabled={disabled}
                        error={fieldErrors[`items.${idx}.category`]}
                        onChange={(e) => handleUpdate(idx, { category: e.target.value })}
                      >
                        {categoryOptions.map((opt) => (
                          <option key={opt.value} value={opt.value}>
                            {opt.label}
                          </option>
                        ))}
                      </SelectField>
                    </div>
                    {showEstimatedMinutes ? (
                      <div className="md:col-span-2">
                        <TextInput
                          id={minsId}
                          type="number"
                          min={CHECKLIST_MINUTES_MIN}
                          max={CHECKLIST_MINUTES_MAX}
                          label="Est. min"
                          placeholder="15"
                          value={item.estimated_minutes}
                          disabled={disabled}
                          error={fieldErrors[`items.${idx}.estimated_minutes`]}
                          onChange={(e) => handleUpdate(idx, { estimated_minutes: e.target.value })}
                        />
                      </div>
                    ) : null}
                  </div>

                  {showResourceFields ? (
                    <div className="grid grid-cols-1 gap-3 md:grid-cols-12">
                      <div className="md:col-span-7">
                        <TextInput
                          id={urlId}
                          type="url"
                          label="Reference URL (https:// only)"
                          maxLength={CHECKLIST_RESOURCE_URL_MAX_CHARS}
                          placeholder="https://github.com/org/workshop-starter"
                          value={item.resource_url}
                          disabled={disabled}
                          error={fieldErrors[`items.${idx}.resource_url`]}
                          onChange={(e) => handleUpdate(idx, { resource_url: e.target.value })}
                        />
                      </div>
                      <div className="md:col-span-5">
                        <TextInput
                          id={labelId}
                          label="Link label (optional)"
                          maxLength={CHECKLIST_RESOURCE_LABEL_MAX_CHARS}
                          placeholder="Clone starter repo"
                          value={item.resource_label}
                          disabled={disabled}
                          error={fieldErrors[`items.${idx}.resource_label`]}
                          onChange={(e) => handleUpdate(idx, { resource_label: e.target.value })}
                        />
                      </div>
                    </div>
                  ) : null}

                  <TextareaField
                    id={descId}
                    label="Instructions (optional, supports Markdown)"
                    rows={2}
                    maxLength={CHECKLIST_DESCRIPTION_MAX_CHARS}
                    placeholder="Add verify command or prerequisite notes for participants."
                    value={item.description}
                    disabled={disabled}
                    error={fieldErrors[`items.${idx}.description`]}
                    onChange={(e) => handleUpdate(idx, { description: e.target.value })}
                  />

                  {showRequiredToggle ? (
                    <div>
                      <label htmlFor={reqId} className="lab-checklist-toggle-label">
                        <Checkbox
                          id={reqId}
                          checked={item.is_required}
                          disabled={disabled}
                          onCheckedChange={(checked) =>
                            handleUpdate(idx, { is_required: checked === true })
                          }
                        />
                        <span className="ui-text-sm text-text-default">
                          Required prerequisite before workshop starts
                        </span>
                      </label>
                    </div>
                  ) : null}
                </Card>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}
