import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Archive, ArrowDown, ArrowUp, Plus, RotateCcw, Save, Trash2 } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { SelectField, TextInput } from '../ui/FormFields';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { RemoteUpdateNotice } from '../ui/RemoteUpdateNotice';
import {
  getAdminEventIntakeQuestions,
  putAdminEventIntakeQuestions,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  countChars,
  INTAKE_HELP_TEXT_MAX_CHARS,
  INTAKE_LABEL_MAX_CHARS,
  INTAKE_MAX_ACTIVE_QUESTIONS,
  INTAKE_OPTION_MAX_CHARS,
  INTAKE_OPTIONS_MAX,
  INTAKE_OPTIONS_MIN,
} from '../../lib/validation';
import type {
  AdminIntakeQuestionView,
  EventStatus,
  IntakeFieldType,
  UpsertIntakeQuestionInput,
} from '../../types/api';

interface QuestionDraft {
  key: string;
  id: string | null;
  label: string;
  help_text: string;
  field_type: IntakeFieldType;
  options: string[];
  is_required: boolean;
  answer_count: number;
  can_change_type: boolean;
  original_field_type: IntakeFieldType | null;
}

const FIELD_TYPE_LABELS: Record<IntakeFieldType, string> = {
  short_text: 'Short text (up to 500 chars)',
  single_select: 'Single choice dropdown',
  multi_select: 'Multiple choice checkboxes',
  boolean: 'Yes / No confirmation checkbox',
};

function toDraft(q: AdminIntakeQuestionView): QuestionDraft {
  return {
    key: q.id,
    id: q.id,
    label: q.label,
    help_text: q.help_text ?? '',
    field_type: q.field_type,
    options: [...q.options],
    is_required: q.is_required,
    answer_count: q.answer_count,
    can_change_type: q.can_change_type,
    original_field_type: q.field_type,
  };
}

function serializeDrafts(drafts: QuestionDraft[]): string {
  return JSON.stringify(
    drafts.map((d) => ({
      id: d.id,
      label: d.label,
      help_text: d.help_text,
      field_type: d.field_type,
      options: d.field_type === 'single_select' || d.field_type === 'multi_select' ? d.options : [],
      is_required: d.is_required,
    })),
  );
}

function fieldTypeUsesOptions(fieldType: IntakeFieldType): boolean {
  return fieldType === 'single_select' || fieldType === 'multi_select';
}

export function AdminEventIntakeTab({
  eventId,
  eventStatus,
  isGlobalAdmin,
  onUpdated,
}: {
  eventId: string;
  eventStatus: EventStatus;
  isGlobalAdmin: boolean;
  onUpdated?: () => Promise<void> | void;
}) {
  const nextTempIdRef = useRef(1);
  const newDraftKey = () => `draft-q-${nextTempIdRef.current++}`;

  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [maxActive, setMaxActive] = useState(INTAKE_MAX_ACTIVE_QUESTIONS);
  const [drafts, setDrafts] = useState<QuestionDraft[]>([]);
  const [baselineSnapshot, setBaselineSnapshot] = useState('[]');
  const [archived, setArchived] = useState<AdminIntakeQuestionView[]>([]);

  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const editableStatus = eventStatus === 'draft' || eventStatus === 'published';
  const canEdit = isGlobalAdmin && editableStatus;

  const hasLoadedRef = useRef(false);

  const loadQuestions = useCallback(async (silent = false) => {
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setLoadError(null);
    }
    try {
      const res = await getAdminEventIntakeQuestions(eventId);
      const nextDrafts = res.active.map(toDraft);
      setMaxActive(res.max_active_questions || INTAKE_MAX_ACTIVE_QUESTIONS);
      setDrafts(nextDrafts);
      setBaselineSnapshot(serializeDrafts(nextDrafts));
      setArchived(res.archived);
      setFieldErrors({});
      hasLoadedRef.current = true;
    } catch (err) {
      if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [eventId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadQuestions();
    });
    return () => {
      active = false;
    };
  }, [loadQuestions]);

  const isDirty = useMemo(
    () => serializeDrafts(drafts) !== baselineSnapshot,
    [drafts, baselineSnapshot],
  );
  const { dialog: unsavedDialog } = useUnsavedChangesGuard(canEdit && isDirty && !saving);

  const {
    hasRemoteUpdate: hasRemoteIntakeUpdate,
    dismiss: dismissRemoteIntakeUpdate,
    markSynced: markIntakeSynced,
    syncNow: syncLatestIntake,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:detail`],
    enabled: Boolean(eventId),
    isDirty: canEdit && isDirty && !saving,
    onCleanUpdate: () => void loadQuestions(true),
  });

  const handleAddQuestion = () => {
    if (!canEdit || drafts.length >= maxActive) return;
    setSaveSuccess(null);
    setSaveError(null);
    setDrafts((prev) => [
      ...prev,
      {
        key: newDraftKey(),
        id: null,
        label: '',
        help_text: '',
        field_type: 'short_text',
        options: [],
        is_required: false,
        answer_count: 0,
        can_change_type: true,
        original_field_type: null,
      },
    ]);
  };

  const handleRestoreArchived = (q: AdminIntakeQuestionView) => {
    if (!canEdit || drafts.length >= maxActive) return;
    setSaveSuccess(null);
    setSaveError(null);
    setDrafts((prev) => [
      ...prev,
      {
        key: newDraftKey(),
        id: null,
        label: q.label,
        help_text: q.help_text ?? '',
        field_type: q.field_type,
        options: [...q.options],
        is_required: q.is_required,
        answer_count: 0,
        can_change_type: true,
        original_field_type: null,
      },
    ]);
  };

  const updateDraft = (index: number, patch: Partial<QuestionDraft>) => {
    setDrafts((prev) =>
      prev.map((item, idx) => (idx === index ? { ...item, ...patch } : item)),
    );
  };

  const moveDraft = (index: number, delta: -1 | 1) => {
    const target = index + delta;
    if (target < 0 || target >= drafts.length) return;
    setDrafts((prev) => {
      const copy = [...prev];
      const [moved] = copy.splice(index, 1);
      copy.splice(target, 0, moved);
      return copy;
    });
  };

  const removeDraft = (index: number) => {
    setDrafts((prev) => prev.filter((_, idx) => idx !== index));
  };

  const handleFieldTypeChange = (index: number, nextType: IntakeFieldType) => {
    const current = drafts[index];
    if (!current) return;
    const usesOptions = fieldTypeUsesOptions(nextType);
    const nextOptions = usesOptions
      ? current.options.length >= INTAKE_OPTIONS_MIN
        ? current.options
        : [...current.options, ...Array(INTAKE_OPTIONS_MIN - current.options.length).fill('')]
      : [];
    updateDraft(index, { field_type: nextType, options: nextOptions });
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    if (!canEdit || saving) return;

    const errs: Record<string, string> = {};
    if (drafts.length > maxActive) {
      errs.questions = `You can have at most ${maxActive} active questions per event.`;
    }

    const payloadQuestions: UpsertIntakeQuestionInput[] = drafts.map((d, idx) => {
      const label = d.label.trim();
      const labelLen = countChars(label);
      if (labelLen < 1 || labelLen > INTAKE_LABEL_MAX_CHARS) {
        errs[`questions.${idx}.label`] = `Enter a question label (1 to ${INTAKE_LABEL_MAX_CHARS} characters).`;
      }

      const helpText = d.help_text.trim();
      if (countChars(helpText) > INTAKE_HELP_TEXT_MAX_CHARS) {
        errs[`questions.${idx}.help_text`] = `Help text must be no more than ${INTAKE_HELP_TEXT_MAX_CHARS} characters.`;
      }

      let cleanOptions: string[] = [];
      if (fieldTypeUsesOptions(d.field_type)) {
        cleanOptions = d.options.map((opt) => opt.trim());
        const seenLower = new Set<string>();
        let hasInvalidOpt = false;
        cleanOptions.forEach((opt, optIdx) => {
          const len = countChars(opt);
          if (len < 1 || len > INTAKE_OPTION_MAX_CHARS) {
            errs[`questions.${idx}.options.${optIdx}`] = `Each option must be 1 to ${INTAKE_OPTION_MAX_CHARS} characters.`;
            hasInvalidOpt = true;
          } else {
            const lower = opt.toLowerCase();
            if (seenLower.has(lower)) {
              errs[`questions.${idx}.options.${optIdx}`] = 'Options must be unique.';
              hasInvalidOpt = true;
            }
            seenLower.add(lower);
          }
        });
        if (!hasInvalidOpt && (cleanOptions.length < INTAKE_OPTIONS_MIN || cleanOptions.length > INTAKE_OPTIONS_MAX)) {
          errs[`questions.${idx}.options`] = `Provide between ${INTAKE_OPTIONS_MIN} and ${INTAKE_OPTIONS_MAX} options.`;
        }
      }

      return {
        id: d.id,
        label,
        help_text: helpText || null,
        field_type: d.field_type,
        options: cleanOptions,
        is_required: d.is_required,
      };
    });

    setFieldErrors(errs);
    setSaveError(null);
    setSaveSuccess(null);
    if (Object.keys(errs).length > 0) {
      setSaveError('Fix the highlighted fields before saving intake questions.');
      return;
    }

    setSaving(true);
    try {
      const updated = await putAdminEventIntakeQuestions(eventId, {
        questions: payloadQuestions,
      });
      const nextDrafts = updated.active.map(toDraft);
      setDrafts(nextDrafts);
      setBaselineSnapshot(serializeDrafts(nextDrafts));
      setArchived(updated.archived);
      setFieldErrors({});
      markIntakeSynced();
      setSaveSuccess('Intake questions updated.');
      await onUpdated?.();
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  if (loading) {
    return <LoadingState label="Loading intake questions…" />;
  }

  if (loadError) {
    return (
      <Alert
        tone="destructive"
        action={
          <Button size="sm" variant="outline" onClick={() => void loadQuestions()}>
            Retry
          </Button>
        }
      >
        {loadError}
      </Alert>
    );
  }

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <RemoteUpdateNotice
        visible={hasRemoteIntakeUpdate}
        message="Event or intake questions were updated elsewhere. Your unsaved draft changes were preserved."
        onSyncLatest={() => syncLatestIntake(() => loadQuestions(true))}
        onDismiss={dismissRemoteIntakeUpdate}
      />
      <Card compact>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
          <div>
            <h2 className="section-title mb-1">Custom attendee intake questions</h2>
            <p className="text-sm text-subtle m-0">
              Ask applicants up to {maxActive} structured questions on the registration form.
              Removing an active question archives it while preserving historical answers.
            </p>
          </div>
          <Badge tone="outline" className="tabular-nums">
            {drafts.length} / {maxActive} active
          </Badge>
        </div>

        {!isGlobalAdmin ? (
          <Alert tone="info" className="mt-4">
            Only global administrators can modify intake questions. Co-organizers have read-only
            access here.
          </Alert>
        ) : !editableStatus ? (
          <Alert tone="info" className="mt-4">
            Intake questions can only be modified while an event is in draft or published status.
          </Alert>
        ) : null}

        {saveError ? (
          <Alert tone="destructive" className="mt-4">
            {saveError}
          </Alert>
        ) : null}
        {saveSuccess ? (
          <Alert tone="success" className="mt-4">
            {saveSuccess}
          </Alert>
        ) : null}

        <form className="form-stack mt-4" onSubmit={handleSave} noValidate>
          {drafts.length === 0 ? (
            <EmptyState
              title="No active intake questions"
              description="Applicants will only see the standard registration reason field until you add custom questions."
            />
          ) : (
            <div role="region" aria-label="Active intake questions" tabIndex={0} className="grid max-h-112 gap-2 overflow-y-auto p-1">
              {drafts.map((q, idx) => {
                if (!canEdit) {
                  return (
                    <div key={q.key} className="min-w-0 rounded-md border border-solid border-border-hairline p-2">
                      <div className="truncate font-medium" title={q.label}>{q.label}</div>
                      <div className="text-xs text-text-muted">
                        {FIELD_TYPE_LABELS[q.field_type]} · {q.is_required ? "Required" : "Optional"} · {q.answer_count} responses
                      </div>
                      {q.help_text || q.options.length ? (
                        <details className="mt-1 text-sm wrap-anywhere">
                          <summary className="cursor-pointer">Question details</summary>
                          {q.help_text ? <p>{q.help_text}</p> : null}
                          {q.options.length ? <ul>{q.options.map((option, index) => <li key={index}>{option}</li>)}</ul> : null}
                        </details>
                      ) : null}
                    </div>
                  );
                }
                const typeChangedWithAnswers =
                  !q.can_change_type &&
                  q.original_field_type !== null &&
                  q.field_type !== q.original_field_type;
                const usesOptions = fieldTypeUsesOptions(q.field_type);
                return (
                  <Card key={q.key} compact className="ui-flex ui-flex-col ui-gap-4 border-border-hairline">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between gap-2">
                      <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
                        <span className="font-mono text-xs font-semibold text-text-subtle">
                          #{idx + 1}
                        </span>
                        {q.is_required ? (
                          <Badge tone="ink">Required</Badge>
                        ) : (
                          <Badge tone="outline">Optional</Badge>
                        )}
                        <Badge tone="neutral" className="tabular-nums">
                          {q.answer_count} {q.answer_count === 1 ? 'response' : 'responses'}
                        </Badge>
                      </div>
                      {canEdit ? (
                        <div className="ui-flex ui-items-center gap-1">
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            aria-label={`Move question ${idx + 1} up`}
                            disabled={idx === 0 || saving}
                            onClick={() => moveDraft(idx, -1)}
                          >
                            <ArrowUp size={14} aria-hidden="true" />
                          </Button>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            aria-label={`Move question ${idx + 1} down`}
                            disabled={idx === drafts.length - 1 || saving}
                            onClick={() => moveDraft(idx, 1)}
                          >
                            <ArrowDown size={14} aria-hidden="true" />
                          </Button>
                          <Button
                            type="button"
                            variant="destructive-outline"
                            size="sm"
                            aria-label={`Remove question ${idx + 1}`}
                            disabled={saving}
                            onClick={() => removeDraft(idx)}
                          >
                            <Trash2 size={14} aria-hidden="true" />
                            Archive
                          </Button>
                        </div>
                      ) : null}
                    </div>

                    {typeChangedWithAnswers ? (
                      <Alert tone="warning">
                        This question already has {q.answer_count} submitted{' '}
                        {q.answer_count === 1 ? 'response' : 'responses'}. Saving a different
                        question type will archive the original question and create a new question.
                      </Alert>
                    ) : null}

                    <div className="grid-2">
                      <TextInput
                        id={`intake-q-label-${q.key}`}
                        label="Question prompt"
                        required
                        maxLength={INTAKE_LABEL_MAX_CHARS}
                        disabled={!canEdit || saving}
                        value={q.label}
                        onChange={(e) => updateDraft(idx, { label: e.target.value })}
                        error={fieldErrors[`questions.${idx}.label`]}
                        placeholder="e.g. What topics would you like covered?"
                      />

                      <SelectField
                        id={`intake-q-type-${q.key}`}
                        label="Answer format"
                        disabled={!canEdit || saving}
                        value={q.field_type}
                        onChange={(e) =>
                          handleFieldTypeChange(idx, e.target.value as IntakeFieldType)
                        }
                        error={fieldErrors[`questions.${idx}.field_type`]}
                      >
                        {(Object.keys(FIELD_TYPE_LABELS) as IntakeFieldType[]).map((ft) => (
                          <option key={ft} value={ft}>
                            {FIELD_TYPE_LABELS[ft]}
                          </option>
                        ))}
                      </SelectField>
                    </div>

                    <TextInput
                      id={`intake-q-help-${q.key}`}
                      label="Help text (optional)"
                      maxLength={INTAKE_HELP_TEXT_MAX_CHARS}
                      disabled={!canEdit || saving}
                      value={q.help_text}
                      onChange={(e) => updateDraft(idx, { help_text: e.target.value })}
                      error={fieldErrors[`questions.${idx}.help_text`]}
                      placeholder="Short guidance displayed under the question"
                    />

                    {usesOptions ? (
                      <div className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                        <div className="ui-flex ui-items-center ui-justify-between">
                          <span className="text-xs font-medium uppercase tracking-wide text-text-subtle">
                            Options ({q.options.length} / {INTAKE_OPTIONS_MAX})
                          </span>
                          {canEdit && q.options.length < INTAKE_OPTIONS_MAX ? (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={saving}
                              onClick={() =>
                                updateDraft(idx, { options: [...q.options, ''] })
                              }
                            >
                              <Plus size={14} aria-hidden="true" />
                              Add option
                            </Button>
                          ) : null}
                        </div>
                        {fieldErrors[`questions.${idx}.options`] ? (
                          <span className="text-xs font-medium text-status-error-text" role="alert">
                            {fieldErrors[`questions.${idx}.options`]}
                          </span>
                        ) : null}
                        <div className="ui-flex ui-flex-col ui-gap-2">
                          {q.options.map((opt, optIdx) => (
                            <div key={`${q.key}-opt-${optIdx}`} className="ui-flex ui-items-start ui-gap-2">
                              <div className="min-w-0 flex-1">
                                <TextInput
                                  id={`intake-q-opt-${q.key}-${optIdx}`}
                                  label={`Option ${optIdx + 1}`}
                                  maxLength={INTAKE_OPTION_MAX_CHARS}
                                  disabled={!canEdit || saving}
                                  value={opt}
                                  onChange={(e) => {
                                    const nextOpts = [...q.options];
                                    nextOpts[optIdx] = e.target.value;
                                    updateDraft(idx, { options: nextOpts });
                                  }}
                                  error={fieldErrors[`questions.${idx}.options.${optIdx}`]}
                                />
                              </div>
                              {canEdit && q.options.length > INTAKE_OPTIONS_MIN ? (
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  className="mt-6"
                                  aria-label={`Remove option ${optIdx + 1}`}
                                  disabled={saving}
                                  onClick={() =>
                                    updateDraft(idx, {
                                      options: q.options.filter((_, o) => o !== optIdx),
                                    })
                                  }
                                >
                                  <Trash2 size={14} aria-hidden="true" />
                                </Button>
                              ) : null}
                            </div>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    <label className="ui-flex ui-items-center gap-2 text-sm text-text-default cursor-pointer select-none">
                      <Checkbox
                        checked={q.is_required}
                        disabled={!canEdit || saving}
                        onCheckedChange={(checked) =>
                          updateDraft(idx, { is_required: checked === true })
                        }
                      />
                      <span>
                        {q.field_type === 'boolean'
                          ? 'Require confirmation (applicant must check Yes to submit)'
                          : 'Required question'}
                      </span>
                    </label>
                  </Card>
                );
              })}
            </div>
          )}

          {canEdit ? (
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={drafts.length >= maxActive || saving}
                onClick={handleAddQuestion}
              >
                <Plus size={14} aria-hidden="true" />
                Add question
              </Button>
              <Button type="submit" size="sm" loading={saving} disabled={saving || !isDirty}>
                <Save size={14} aria-hidden="true" />
                Save questions
              </Button>
            </div>
          ) : null}
        </form>
      </Card>

      {archived.length > 0 ? (
        <Card compact>
          <div className="ui-flex ui-items-center ui-gap-2 mb-3">
            <Archive size={16} aria-hidden="true" />
            <h3 className="section-title m-0">Archived questions ({archived.length})</h3>
          </div>
          <p className="text-sm text-subtle m-0 mb-4">
            Historical answers for archived questions remain visible on submitted applications and
            CSV exports. Duplicating an archived question creates a new active question.
          </p>
          <ul className="ui-m-0 max-h-64 overflow-y-auto list-none divide-y divide-border-hairline p-1" aria-label="Archived intake questions" tabIndex={0}>
            {archived.map((aq) => (
              <li
                key={aq.id}
                className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 py-1.5"
              >
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium text-text-strong" title={aq.label}>{aq.label}</div>
                  <div className="text-xs text-text-subtle">
                    {FIELD_TYPE_LABELS[aq.field_type]} · {aq.answer_count}{' '}
                    {aq.answer_count === 1 ? 'response' : 'responses'}
                  </div>
                </div>
                {canEdit ? (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={drafts.length >= maxActive || saving}
                    onClick={() => handleRestoreArchived(aq)}
                  >
                    <RotateCcw size={14} aria-hidden="true" />
                    Duplicate as new
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        </Card>
      ) : null}

      {unsavedDialog}
    </div>
  );
}
