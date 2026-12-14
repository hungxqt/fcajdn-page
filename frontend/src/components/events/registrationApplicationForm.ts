import type { RegistrationDraft } from '../../lib/registrationDraft';
import { countChars, INTAKE_SHORT_TEXT_MAX_CHARS, validateRegistrationReason } from '../../lib/validation';
import type { IntakeAnswerInput, IntakeQuestionView } from '../../types/api';

export function orderRegistrationQuestions(questions: readonly IntakeQuestionView[]) {
  return [...questions].sort((a, b) => a.display_order - b.display_order);
}

export function registrationFieldId(prefix: string, field: string) {
  if (field === 'reason') return `${prefix}-reason`;
  if (field === 'self_reported_source') return `${prefix}-self-reported-source`;
  return `${prefix}-answer-${field.slice('answers.'.length)}`;
}

export function confirmationError(label: string) {
  return `Please confirm: ${label}`;
}

export function validateRegistrationApplication(draft: RegistrationDraft, questions: readonly IntakeQuestionView[]) {
  const errors: Record<string, string> = {};
  const answers: IntakeAnswerInput[] = [];
  const reasonError = validateRegistrationReason(draft.reason);
  if (reasonError) errors.reason = reasonError;

  for (const q of questions) {
    const key = `answers.${q.id}`;
    const raw = draft.answers[q.id];
    if (q.field_type === 'short_text') {
      const text = typeof raw === 'string' ? raw.trim() : '';
      if (q.is_required && !text) {
        errors[key] = 'Please answer this required question.';
      } else if (countChars(text) > INTAKE_SHORT_TEXT_MAX_CHARS) {
        errors[key] = `Answer must be no more than ${INTAKE_SHORT_TEXT_MAX_CHARS} characters.`;
      } else if (text) {
        answers.push({ question_id: q.id, value: text });
      }
    } else if (q.field_type === 'single_select') {
      const selected = typeof raw === 'string' && q.options.includes(raw) ? raw : '';
      if (q.is_required && !selected) {
        errors[key] = 'Please choose one option.';
      } else if (selected) {
        answers.push({ question_id: q.id, value: selected });
      }
    } else if (q.field_type === 'multi_select') {
      const selected = Array.isArray(raw) ? q.options.filter((option) => raw.includes(option)) : [];
      if (q.is_required && selected.length === 0) {
        errors[key] = 'Please select at least one option.';
      } else if (selected.length > 0) {
        answers.push({ question_id: q.id, value: selected });
      }
    } else if (q.field_type === 'boolean') {
      const checked = raw === true;
      if (q.is_required && !checked) {
        errors[key] = confirmationError(q.label);
      } else {
        answers.push({ question_id: q.id, value: checked });
      }
    }
  }

  return { errors, reason: draft.reason.trim(), answers };
}
