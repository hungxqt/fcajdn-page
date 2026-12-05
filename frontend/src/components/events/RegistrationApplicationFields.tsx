import { Checkbox } from '../ui/Checkbox';
import { Field, TextareaField } from '../ui/FormFields';
import { Input } from '../ui/Input';
import { NativeSelect } from '../ui/NativeSelect';
import { SELF_REPORTED_SOURCE_OPTIONS } from '../../lib/attribution';
import type { RegistrationAnswerDraft, RegistrationDraft } from '../../lib/registrationDraft';
import {
  countChars,
  INTAKE_SHORT_TEXT_MAX_CHARS,
  REGISTRATION_REASON_MAX,
  REGISTRATION_REASON_MIN,
} from '../../lib/validation';
import type { IntakeQuestionView } from '../../types/api';
import { confirmationError, registrationFieldId } from './registrationApplicationForm';

const checkboxRow = 'ui-flex min-h-control-lg min-w-0 cursor-pointer ui-items-center ui-gap-2 py-0.5 ui-text-sm text-text-default';

function RequiredMarker() {
  return <><span aria-hidden="true"> *</span><span className="sr-only"> required</span></>;
}

export function RegistrationApplicationFields({
  idPrefix,
  questions,
  draft,
  errors,
  onReasonChange,
  onReasonBlur,
  onAnswerChange,
  onSelfReportedSourceChange,
  autoFocus,
}: {
  idPrefix: string;
  questions: readonly IntakeQuestionView[];
  draft: RegistrationDraft;
  errors: Record<string, string>;
  onReasonChange: (value: string) => void;
  onReasonBlur?: () => void;
  onAnswerChange: (id: string, value: RegistrationAnswerDraft) => void;
  onSelfReportedSourceChange?: (value: string) => void;
  autoFocus?: boolean;
}) {
  return (
    <>
      <TextareaField
        autoFocus={autoFocus}
        id={registrationFieldId(idPrefix, 'reason')}
        label="Reason for attending"
        required
        rows={5}
        placeholder="Briefly share what you hope to get from the event…"
        value={draft.reason}
        onBlur={onReasonBlur}
        onChange={(event) => onReasonChange(event.target.value)}
        error={errors.reason}
        hint={`${countChars(draft.reason.trim())}/${REGISTRATION_REASON_MAX} characters (${REGISTRATION_REASON_MIN} minimum).`}
        persistentHint
      />

      {questions.map((q) => {
        const key = `answers.${q.id}`;
        const id = registrationFieldId(idPrefix, key);
        const raw = draft.answers[q.id];
        const error = errors[key] && q.field_type === 'boolean' && q.is_required
          ? confirmationError(q.label)
          : errors[key];
        const hintId = q.help_text ? `${id}-hint` : undefined;
        const errorId = error ? `${id}-error` : undefined;
        const describedBy = [hintId, errorId].filter(Boolean).join(' ') || undefined;

        if (q.field_type === 'short_text' || q.field_type === 'single_select') {
          const value = typeof raw === 'string' ? raw : '';
          const control = {
            id,
            required: q.is_required,
            'aria-describedby': describedBy,
            'aria-invalid': Boolean(error) || undefined,
          };
          return (
            <Field key={q.id} id={id} label={q.label} required={q.is_required} error={error} hint={q.help_text ?? undefined} persistentHint>
              {q.field_type === 'short_text' ? (
                <Input {...control} maxLength={INTAKE_SHORT_TEXT_MAX_CHARS} value={value} onChange={(e) => onAnswerChange(q.id, e.target.value)} />
              ) : (
                <NativeSelect {...control} className="w-full" value={q.options.includes(value) ? value : ''} onChange={(e) => onAnswerChange(q.id, e.target.value)}>
                  <option value="">Select an option…</option>
                  {q.options.map((option) => <option key={option} value={option}>{option}</option>)}
                </NativeSelect>
              )}
            </Field>
          );
        }

        const help = q.help_text ? (
          <span id={hintId} className="block wrap-anywhere ui-text-xs text-text-subtle">{q.help_text}</span>
        ) : null;
        const feedback = error ? (
          <span id={errorId} className="wrap-anywhere ui-text-xs font-medium text-status-error-text" role="alert">{error}</span>
        ) : null;

        if (q.field_type === 'multi_select') {
          const selected = Array.isArray(raw) ? raw : [];
          return (
            <fieldset key={q.id} aria-describedby={describedBy} className="ui-m-0 min-w-0 ui-flex ui-flex-col ui-gap-2 border-0 p-0">
              <legend className="wrap-anywhere ui-text-sm font-medium text-text-strong">
                {q.label}{q.is_required ? <> <RequiredMarker /></> : null}
              </legend>
              {help}
              <div className="min-w-0 rounded-md border border-solid border-border-hairline bg-surface-subtle px-3 py-1">
                {q.options.map((option, index) => {
                  const optionId = index === 0 ? id : `${id}-${index}`;
                  return (
                    <label key={option} htmlFor={optionId} className={checkboxRow}>
                      <Checkbox
                        id={optionId}
                        checked={selected.includes(option)}
                        aria-describedby={describedBy}
                        aria-invalid={Boolean(error) || undefined}
                        onCheckedChange={(checked) => onAnswerChange(q.id, checked === true
                          ? [...selected, option]
                          : selected.filter((value) => value !== option))}
                      />
                      <span className="min-w-0 wrap-anywhere">{option}</span>
                    </label>
                  );
                })}
              </div>
              {feedback}
            </fieldset>
          );
        }

        return (
          <div key={q.id} className="min-w-0 ui-flex ui-flex-col ui-gap-1">
            <label htmlFor={id} className={checkboxRow}>
              <Checkbox
                id={id}
                checked={raw === true}
                aria-describedby={describedBy}
                aria-invalid={Boolean(error) || undefined}
                onCheckedChange={(checked) => onAnswerChange(q.id, checked === true)}
              />
              <span className="min-w-0 wrap-anywhere font-medium text-text-strong">
                {q.label}{q.is_required ? <> <RequiredMarker /></> : null}
              </span>
            </label>
            {help}
            {feedback}
          </div>
        );
      })}

      {onSelfReportedSourceChange ? (
        <Field
          id={registrationFieldId(idPrefix, 'self_reported_source')}
          label="How did you hear about this event? (optional)"
          hint="Helps community organizers understand which outreach channels reach builders best."
        >
          <NativeSelect
            id={registrationFieldId(idPrefix, 'self_reported_source')}
            className="w-full"
            value={draft.self_reported_source ?? ''}
            onChange={(event) => onSelfReportedSourceChange(event.target.value)}
          >
            <option value="">Select a source (optional)…</option>
            {SELF_REPORTED_SOURCE_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </NativeSelect>
        </Field>
      ) : null}
    </>
  );
}
