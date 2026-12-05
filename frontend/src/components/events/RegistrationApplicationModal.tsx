import { useEffect, useState, type FormEvent } from 'react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { validateRegistrationReason } from '../../lib/validation';
import { ProfileIncompleteNotice } from './ProfileIncompleteNotice';
import { RegistrationApplicationFields } from './RegistrationApplicationFields';
import { orderRegistrationQuestions, registrationFieldId, validateRegistrationApplication } from './registrationApplicationForm';
import { loadRegistrationDraft, saveRegistrationDraft, type RegistrationDraft } from '../../lib/registrationDraft';
import type { IntakeAnswerInput, IntakeQuestionView, UserView } from '../../types/api';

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
  onSubmit: (payload: {
    reason: string;
    answers: IntakeAnswerInput[];
    selfReportedSource?: string;
  }) => Promise<void> | void;
}) {
  const [draft, setDraft] = useState<RegistrationDraft>(() =>
    (draftKey ? loadRegistrationDraft(user.id, draftKey) : null) ?? { reason: '', answers: {} },
  );
  const [reasonTouched, setReasonTouched] = useState(false);
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    if (draftKey) saveRegistrationDraft(user.id, draftKey, draft);
  }, [draftKey, user.id, draft]);

  if (!open) return null;

  const orderedQuestions = orderRegistrationQuestions(questions);
  const clearError = (key: string) => {
    setLocalErrors((current) => {
      if (!current[key]) return current;
      const next = { ...current };
      delete next[key];
      return next;
    });
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const { errors, reason, answers } = validateRegistrationApplication(draft, orderedQuestions);
    setReasonTouched(true);
    setLocalErrors(errors);
    const first = Object.keys(errors)[0];
    if (first) {
      document.getElementById(registrationFieldId('registration', first))?.focus();
      return;
    }
    const selfReportedSource = draft.self_reported_source?.trim();
    await onSubmit(
      selfReportedSource
        ? { reason, answers, selfReportedSource }
        : { reason, answers },
    );
  };

  return (
    <Modal
      open={open}
      size="lg"
      title={isReapply ? 'Submit another registration' : 'Register for event'}
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <p id="registration-submit-note" className="ui-m-0 w-full text-sm text-text-muted sm:text-right">
            You can’t edit your answers after submitting.
          </p>
          <Button size="lg" variant="secondary" onClick={onClose} disabled={submitting}>
            Cancel
          </Button>
          <Button size="lg" type="submit" form="registration-apply-form" aria-describedby="registration-submit-note" loading={submitting}>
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
        <RegistrationApplicationFields
          idPrefix="registration"
          autoFocus
          questions={orderedQuestions}
          draft={draft}
          errors={{ ...fieldErrors, ...localErrors }}
          onReasonBlur={() => {
            if (reasonTouched) {
              const reason = validateRegistrationReason(draft.reason);
              if (reason) setLocalErrors((current) => ({ ...current, reason }));
              else clearError('reason');
            }
          }}
          onReasonChange={(reason) => {
            setReasonTouched(true);
            setDraft((current) => ({ ...current, reason }));
            clearError('reason');
          }}
          onAnswerChange={(id, value) => {
            setDraft((current) => ({ ...current, answers: { ...current.answers, [id]: value } }));
            clearError(`answers.${id}`);
          }}
          onSelfReportedSourceChange={(value) => {
            setDraft((current) => ({
              ...current,
              self_reported_source: value || undefined,
            }));
          }}
        />
      </form>
    </Modal>
  );
}
