import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Checkbox } from '../ui/Checkbox';
import { SelectField, TextareaField, TextInput } from '../ui/FormFields';
import {
  countChars,
  INTAKE_SHORT_TEXT_MAX_CHARS,
  REGISTRATION_REASON_MAX,
  REGISTRATION_REASON_MIN,
  validateRegistrationReason,
} from '../../lib/validation';
import { ProfileIncompleteNotice } from './ProfileIncompleteNotice';
import { loadRegistrationDraft, saveRegistrationDraft, type RegistrationAnswerDraft } from '../../lib/registrationDraft';
import type { IntakeAnswerInput, IntakeQuestionView, UserView } from '../../types/api';

type AnswerDraftValue = RegistrationAnswerDraft;

export function RegistrationApplicationModal({
  open,
  eventTitle,
  user,
  questions = [],
  draftKey,
  isReapply = false,
  notice = null,
  missingProfileItems = null,
  onUpdateProfile,
  submitting,
  formError,
  fieldErrors,
  onClose,
  onSubmit,
}: {
  open: boolean;
  eventTitle: string;
  user: UserView;
  questions?: IntakeQuestionView[];
  /** Event id: the reason and answers are kept as a draft per user and event in `sessionStorage`. */
  draftKey?: string;
  isReapply?: boolean;
  notice?: string | null;
  /** Missing profile items (from the signed-in profile or a `profile_incomplete` reply): shows the notice instead of navigating away. */
  missingProfileItems?: string[] | null;
  onUpdateProfile?: () => void;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onClose: () => void;
  onSubmit: (payload: { reason: string; answers: IntakeAnswerInput[] }) => Promise<void> | void;
}) {
  const [initialDraft] = useState(() => (draftKey ? loadRegistrationDraft(user.id, draftKey) : null));
  const [reason, setReason] = useState(initialDraft?.reason ?? '');
  const [reasonTouched, setReasonTouched] = useState(false);
  const [answersById, setAnswersById] = useState<Record<string, AnswerDraftValue>>(initialDraft?.answers ?? {});

  useEffect(() => {
    if (draftKey) saveRegistrationDraft(user.id, draftKey, { reason, answers: answersById });
  }, [draftKey, user.id, reason, answersById]);
  const [localError, setLocalError] = useState<string | null>(null);
  const [localAnswerErrors, setLocalAnswerErrors] = useState<Record<string, string>>({});

  const orderedQuestions = useMemo(
    () => [...questions].sort((a, b) => a.display_order - b.display_order),
    [questions],
  );

  if (!open) return null;

  const trimmedLength = countChars(reason.trim());
  const reasonError = localError ?? fieldErrors.reason;

  const setAnswer = (questionId: string, value: AnswerDraftValue) => {
    setAnswersById((prev) => ({ ...prev, [questionId]: value }));
    setLocalAnswerErrors((prev) => {
      if (!prev[questionId]) return prev;
      const next = { ...prev };
      delete next[questionId];
      return next;
    });
  };

  const toggleMultiOption = (questionId: string, option: string, checked: boolean) => {
    setAnswersById((prev) => {
      const existing = Array.isArray(prev[questionId]) ? prev[questionId] : [];
      const next = checked
        ? existing.includes(option)
          ? existing
          : [...existing, option]
        : existing.filter((o) => o !== option);
      return { ...prev, [questionId]: next };
    });
    setLocalAnswerErrors((prev) => {
      if (!prev[questionId]) return prev;
      const next = { ...prev };
      delete next[questionId];
      return next;
    });
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const error = validateRegistrationReason(reason);
    const nextAnswerErrors: Record<string, string> = {};
    const answers: IntakeAnswerInput[] = [];

    for (const q of orderedQuestions) {
      const raw = answersById[q.id];
      if (q.field_type === 'short_text') {
        const text = typeof raw === 'string' ? raw.trim() : '';
        if (q.is_required && !text) {
          nextAnswerErrors[q.id] = 'Please answer this required question.';
        } else if (countChars(text) > INTAKE_SHORT_TEXT_MAX_CHARS) {
          nextAnswerErrors[q.id] = `Answer must be no more than ${INTAKE_SHORT_TEXT_MAX_CHARS} characters.`;
        } else if (text.length > 0) {
          answers.push({ question_id: q.id, value: text });
        }
      } else if (q.field_type === 'single_select') {
        const selected = typeof raw === 'string' ? raw : '';
        if (q.is_required && !selected) {
          nextAnswerErrors[q.id] = 'Please choose one option.';
        } else if (selected) {
          answers.push({ question_id: q.id, value: selected });
        }
      } else if (q.field_type === 'multi_select') {
        const selected = Array.isArray(raw) ? raw : [];
        if (q.is_required && selected.length === 0) {
          nextAnswerErrors[q.id] = 'Please select at least one option.';
        } else if (selected.length > 0) {
          answers.push({ question_id: q.id, value: selected });
        }
      } else if (q.field_type === 'boolean') {
        const checked = raw === true;
        if (q.is_required && !checked) {
          nextAnswerErrors[q.id] = 'Please confirm this required requirement to proceed.';
        } else {
          answers.push({ question_id: q.id, value: checked });
        }
      }
    }

    setReasonTouched(true);
    setLocalError(error);
    setLocalAnswerErrors(nextAnswerErrors);

    if (error) {
      document.getElementById('registration-reason')?.focus();
      return;
    }
    const firstFailedQuestionId = Object.keys(nextAnswerErrors)[0];
    if (firstFailedQuestionId) {
      document.getElementById(`intake-answer-${firstFailedQuestionId}`)?.focus();
      return;
    }

    await onSubmit({ reason: reason.trim(), answers });
  };

  return (
    <Modal
      open={open}
      size="lg"
      title={isReapply ? 'Submit another registration' : 'Register for event'}
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button size="lg" variant="secondary" onClick={onClose} disabled={submitting}>
            Cancel
          </Button>
          <Button size="lg" type="submit" form="registration-apply-form" loading={submitting}>
            Submit registration
          </Button>
        </>
      }
    >
      <form
        id="registration-apply-form"
        className="min-w-0 ui-flex ui-flex-col ui-gap-4"
        onSubmit={handleSubmit}
        noValidate
      >
        <div className="min-w-0 rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-1">
          <p className="ui-m-0 ui-text-sm leading-body-sm text-text-muted wrap-anywhere">
            Event: <strong className="font-semibold text-text-strong">{eventTitle}</strong>
          </p>
          <p className="ui-m-0 ui-text-sm leading-body-sm text-text-muted wrap-anywhere">
            Registering as {user.name} ({user.email})
          </p>
        </div>
        {missingProfileItems && onUpdateProfile ? (
          <ProfileIncompleteNotice
            missingItems={missingProfileItems}
            onUpdateProfile={onUpdateProfile}
          />
        ) : null}
        {notice ? <Alert tone="warning">{notice}</Alert> : null}
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}
        <TextareaField
          autoFocus
          id="registration-reason"
          label="Reason for attending"
          required
          rows={5}
          placeholder="Briefly share what you hope to get from the event…"
          value={reason}
          onBlur={() => {
            if (reasonTouched) {
              setLocalError(validateRegistrationReason(reason));
            }
          }}
          onChange={(event) => {
            setReasonTouched(true);
            setReason(event.target.value);
            if (localError) setLocalError(null);
          }}
          error={reasonError}
          hint={`${trimmedLength}/${REGISTRATION_REASON_MAX} characters (${REGISTRATION_REASON_MIN} minimum).`}
          persistentHint
        />

        {orderedQuestions.map((q) => {
          const inputId = `intake-answer-${q.id}`;
          const err = localAnswerErrors[q.id] ?? fieldErrors[`answers.${q.id}`];

          if (q.field_type === 'short_text') {
            const val = typeof answersById[q.id] === 'string' ? (answersById[q.id] as string) : '';
            return (
              <TextInput
                key={q.id}
                id={inputId}
                label={q.label}
                required={q.is_required}
                maxLength={INTAKE_SHORT_TEXT_MAX_CHARS}
                value={val}
                onChange={(e) => setAnswer(q.id, e.target.value)}
                error={err}
                hint={q.help_text ?? undefined}
              />
            );
          }

          if (q.field_type === 'single_select') {
            const val = typeof answersById[q.id] === 'string' ? (answersById[q.id] as string) : '';
            return (
              <SelectField
                key={q.id}
                id={inputId}
                label={q.label}
                required={q.is_required}
                value={val}
                onChange={(e) => setAnswer(q.id, e.target.value)}
                error={err}
                hint={q.help_text ?? undefined}
              >
                <option value="">Select an option…</option>
                {q.options.map((opt) => (
                  <option key={opt} value={opt}>
                    {opt}
                  </option>
                ))}
              </SelectField>
            );
          }

          if (q.field_type === 'multi_select') {
            const selected = Array.isArray(answersById[q.id])
              ? (answersById[q.id] as string[])
              : [];
            return (
              <fieldset
                key={q.id}
                id={inputId}
                tabIndex={-1}
                className="ui-m-0 min-w-0 ui-flex ui-flex-col ui-gap-2 border-0 p-0"
              >
                <legend className="wrap-anywhere ui-text-sm font-medium text-text-strong">
                  {q.label}
                  {q.is_required ? <span aria-hidden="true"> *</span> : null}
                </legend>
                {q.help_text ? (
                  <span className="wrap-anywhere ui-text-xs text-text-subtle">{q.help_text}</span>
                ) : null}
                <div className="min-w-0 ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                  {q.options.map((opt) => (
                    <label
                      key={opt}
                      className="min-w-0 ui-flex ui-items-center ui-gap-2 ui-text-sm text-text-default cursor-pointer"
                    >
                      <Checkbox
                        checked={selected.includes(opt)}
                        onCheckedChange={(checked) =>
                          toggleMultiOption(q.id, opt, checked === true)
                        }
                      />
                      <span className="min-w-0 wrap-anywhere">{opt}</span>
                    </label>
                  ))}
                </div>
                {err ? (
                  <span className="wrap-anywhere ui-text-xs font-medium text-status-error-text" role="alert">
                    {err}
                  </span>
                ) : null}
              </fieldset>
            );
          }

          const checked = answersById[q.id] === true;
          return (
            <div key={q.id} className="min-w-0 ui-flex ui-flex-col ui-gap-1">
              <label className="min-w-0 ui-flex ui-items-start gap-2.5 ui-text-sm text-text-default cursor-pointer">
                <Checkbox
                  id={inputId}
                  checked={checked}
                  aria-invalid={Boolean(err) || undefined}
                  onCheckedChange={(next) => setAnswer(q.id, next === true)}
                />
                <span className="min-w-0 wrap-anywhere">
                  <span className="font-medium text-text-strong">
                    {q.label}
                    {q.is_required ? <span aria-hidden="true"> *</span> : null}
                  </span>
                  {q.help_text ? (
                    <span className="block ui-text-xs text-text-subtle">{q.help_text}</span>
                  ) : null}
                </span>
              </label>
              {err ? (
                <span className="wrap-anywhere ui-text-xs font-medium text-status-error-text" role="alert">
                  {err}
                </span>
              ) : null}
            </div>
          );
        })}
      </form>
    </Modal>
  );
}
