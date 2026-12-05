import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { DateTimeInput } from '../../ui/DateTimeInput';
import { SelectField, TextInput, TextareaField } from '../../ui/FormFields';
import { Modal } from '../../ui/Modal';
import {
  createAdminEventPrepTask,
  updateAdminEventPrepTask,
} from '../../../lib/eventPrepApi';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from '../../../lib/format';
import {
  PREP_ASSIGNEE_ROLE_LABELS,
  PREP_CATEGORIES,
  PREP_CATEGORY_META,
  PREP_STATUS_LABELS,
} from '../../../lib/prepCategories';
import { countChars } from '../../../lib/validation';
import type {
  PrepAssigneeOptionView,
  PrepCategory,
  PrepTaskStatus,
  PrepTaskView,
} from '../../../types/api';

export interface PrepTaskModalProps {
  open: boolean;
  mode: 'create' | 'edit';
  eventId: string;
  eventTimezone?: string | null;
  task?: PrepTaskView | null;
  eligibleAssignees: PrepAssigneeOptionView[];
  onSaved: (task: PrepTaskView) => void;
  onClose: () => void;
}

export function PrepTaskModal(props: PrepTaskModalProps) {
  if (!props.open) {
    return null;
  }
  const key = props.mode === 'edit' ? `edit-${props.task?.id ?? 'none'}` : 'create';
  return <PrepTaskModalInner key={key} {...props} />;
}

function PrepTaskModalInner({
  mode,
  eventId,
  eventTimezone,
  task,
  eligibleAssignees,
  onSaved,
  onClose,
}: PrepTaskModalProps) {
  const formId = useId();
  const categoryId = useId();
  const titleId = useId();
  const notesId = useId();
  const assigneeId = useId();
  const dueAtId = useId();
  const statusId = useId();

  const notesRef = useRef<HTMLTextAreaElement | null>(null);
  const tz = eventTimezone || DEFAULT_DISPLAY_TIME_ZONE;

  const isEdit = mode === 'edit' && Boolean(task);
  const [category, setCategory] = useState<PrepCategory>(isEdit && task ? task.category : 'venue');
  const [title, setTitle] = useState(isEdit && task ? task.title : '');
  const [notes, setNotes] = useState(isEdit && task ? (task.notes ?? '') : '');
  const [assigneeUserId, setAssigneeUserId] = useState(
    isEdit && task ? (task.assignee?.user_id ?? '') : '',
  );
  const [dueAtLocal, setDueAtLocal] = useState(
    isEdit && task ? toDatetimeLocalValue(task.due_at, tz) : '',
  );
  const [status, setStatus] = useState<PrepTaskStatus>(isEdit && task ? task.status : 'todo');
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmedTitle = title.trim();
    const trimmedNotes = notes.trim();
    const errs: Record<string, string> = {};

    const titleLen = countChars(trimmedTitle);
    if (titleLen < 3 || titleLen > 160) {
      errs.title = 'Title must be between 3 and 160 characters.';
    }
    if (trimmedNotes && countChars(trimmedNotes) > 600) {
      errs.notes = 'Notes must be 600 characters or fewer.';
    }

    let dueAtIso: string | null = null;
    if (dueAtLocal.trim() !== '') {
      dueAtIso = toIsoUtcOrNull(dueAtLocal, tz, isEdit ? task?.due_at : null);
      if (!dueAtIso) {
        errs.due_at = 'Enter a complete valid due date and time.';
      }
    }

    if (Object.keys(errs).length > 0) {
      setFieldErrors(errs);
      if (errs.title) {
        document.getElementById(titleId)?.focus();
      } else if (errs.notes) {
        notesRef.current?.focus();
      }
      return;
    }

    setSubmitting(true);
    setFieldErrors({});
    setFormError(null);
    try {
      const saved =
        isEdit && task
          ? await updateAdminEventPrepTask(eventId, task.id, {
              category,
              title: trimmedTitle,
              notes: trimmedNotes ? trimmedNotes : null,
              status,
              assignee_user_id: assigneeUserId || null,
              due_at: dueAtIso,
            })
          : await createAdminEventPrepTask(eventId, {
              category,
              title: trimmedTitle,
              notes: trimmedNotes ? trimmedNotes : null,
              assignee_user_id: assigneeUserId || null,
              due_at: dueAtIso,
            });
      onSaved(saved);
      onClose();
    } catch (err) {
      const serverFields = extractFieldErrors(err);
      if (Object.keys(serverFields).length > 0) {
        setFieldErrors(serverFields);
      } else {
        setFormError(getFriendlyErrorMessage(err));
      }
    } finally {
      setSubmitting(false);
    }
  };

  useEffect(() => {
    // Keep title focused cleanly when modal opens without needing imperative reset effects.
  }, []);

  return (
    <Modal
      open
      title={isEdit ? 'Edit prep task' : 'Add prep task'}
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form={formId} loading={submitting}>
            {isEdit ? 'Save task' : 'Add task'}
          </Button>
        </>
      }
    >
      <form id={formId} className="form-stack" onSubmit={handleSubmit} noValidate>
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <SelectField
          id={categoryId}
          label="Category"
          required
          value={category}
          disabled={submitting}
          onChange={(e) => setCategory(e.target.value as PrepCategory)}
        >
          {PREP_CATEGORIES.map((cat) => (
            <option key={cat} value={cat}>
              {PREP_CATEGORY_META[cat].label}
            </option>
          ))}
        </SelectField>

        <TextInput
          id={titleId}
          name="title"
          label="Task title"
          required
          autoFocus
          maxLength={160}
          disabled={submitting}
          value={title}
          error={fieldErrors.title}
          hint={`${countChars(title.trim())}/160 characters (3–160 required)`}
          onChange={(e) => {
            setTitle(e.target.value);
            if (fieldErrors.title) {
              setFieldErrors((prev) => ({ ...prev, title: '' }));
            }
          }}
        />

        <TextareaField
          ref={notesRef}
          id={notesId}
          name="notes"
          label="Internal notes (optional)"
          rows={3}
          maxLength={600}
          disabled={submitting}
          value={notes}
          error={fieldErrors.notes}
          hint={`Organizer-only operational notes (${countChars(notes.trim())}/600)`}
          persistentHint
          onChange={(e) => {
            setNotes(e.target.value);
            if (fieldErrors.notes) {
              setFieldErrors((prev) => ({ ...prev, notes: '' }));
            }
          }}
        />

        <SelectField
          id={assigneeId}
          label="Assignee (optional)"
          value={assigneeUserId}
          error={fieldErrors.assignee_user_id}
          disabled={submitting}
          onChange={(e) => {
            setAssigneeUserId(e.target.value);
            if (fieldErrors.assignee_user_id) {
              setFieldErrors((prev) => ({ ...prev, assignee_user_id: '' }));
            }
          }}
        >
          <option value="">Unassigned</option>
          {eligibleAssignees.map((person) => (
            <option key={person.user_id} value={person.user_id}>
              {person.display_name} ({PREP_ASSIGNEE_ROLE_LABELS[person.role_label]})
            </option>
          ))}
        </SelectField>

        <div className="ui-flex-col ui-gap-1">
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
            <label htmlFor={dueAtId} className="text-sm font-medium text-text-strong">
              Due date &amp; time ({tz})
            </label>
            {dueAtLocal ? (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={submitting}
                onClick={() => {
                  setDueAtLocal('');
                  setFieldErrors((prev) => ({ ...prev, due_at: '' }));
                }}
              >
                Clear due date
              </Button>
            ) : null}
          </div>
          <DateTimeInput
            id={dueAtId}
            value={dueAtLocal}
            disabled={submitting}
            aria-invalid={fieldErrors.due_at ? true : false}
            aria-describedby={fieldErrors.due_at ? `${dueAtId}-error` : undefined}
            onChange={(e) => {
              setDueAtLocal(e.target.value);
              if (fieldErrors.due_at) {
                setFieldErrors((prev) => ({ ...prev, due_at: '' }));
              }
            }}
          />
          {fieldErrors.due_at ? (
            <p id={`${dueAtId}-error`} className="m-0 text-xs text-status-error-text">
              {fieldErrors.due_at}
            </p>
          ) : null}
        </div>

        {isEdit ? (
          <SelectField
            id={statusId}
            label="Status"
            value={status}
            disabled={submitting}
            onChange={(e) => setStatus(e.target.value as PrepTaskStatus)}
          >
            {(['todo', 'in_progress', 'done', 'skipped'] as PrepTaskStatus[]).map((st) => (
              <option key={st} value={st}>
                {PREP_STATUS_LABELS[st]}
              </option>
            ))}
          </SelectField>
        ) : null}
      </form>
    </Modal>
  );
}
