import { Plus, Trash2 } from 'lucide-react';
import { useEffect, useId, useState, type FormEvent } from 'react';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  createAdminEventPoll,
  listApprovedEventSessions,
  updateAdminEventPoll,
} from '../../lib/livePollsApi';
import type {
  AdminEventPollView,
  PollEligibilityMode,
  PollKind,
  PollOptionInput,
  PollResultsVisibility,
  PublicProgramItemView,
} from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Checkbox } from '../ui/Checkbox';
import { SelectField, TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export interface AdminPollFormModalProps {
  open: boolean;
  eventId: string;
  editingPoll: AdminEventPollView | null;
  onClose: () => void;
  onSaved: (poll: AdminEventPollView, isNew: boolean) => void;
}

const DEFAULT_OPTIONS = (): PollOptionInput[] => [
  { label: '', is_correct: false },
  { label: '', is_correct: false },
];

function AdminPollFormBody({
  formId,
  eventId,
  editingPoll,
  setSubmitting,
  onSaved,
}: {
  formId: string;
  eventId: string;
  editingPoll: AdminEventPollView | null;
  setSubmitting: (busy: boolean) => void;
  onSaved: (poll: AdminEventPollView, isNew: boolean) => void;
}) {
  const isLockedPoll = Boolean(
    editingPoll &&
      (editingPoll.status !== 'draft' ||
        editingPoll.opened_at !== null ||
        editingPoll.total_voters > 0),
  );
  const isRevealed = Boolean(editingPoll?.answer_revealed_at);

  const [question, setQuestion] = useState(editingPoll?.question ?? '');
  const [description, setDescription] = useState(editingPoll?.description ?? '');
  const [submissionId, setSubmissionId] = useState(editingPoll?.submission_id ?? '');
  const [pollKind, setPollKind] = useState<PollKind>(editingPoll?.poll_kind ?? 'single_choice');
  const [quizAllowMultiple, setQuizAllowMultiple] = useState(
    editingPoll?.poll_kind === 'quiz' ? editingPoll.allow_multiple : false,
  );
  const [maxSelections, setMaxSelections] = useState(
    String(Math.max(editingPoll?.max_selections ?? 2, 2)),
  );
  const [eligibilityMode, setEligibilityMode] = useState<PollEligibilityMode>(
    editingPoll?.eligibility_mode ?? 'confirmed_participants',
  );
  const [resultsVisibility, setResultsVisibility] = useState<PollResultsVisibility>(
    editingPoll?.results_visibility ?? 'live',
  );
  const [isAnonymous, setIsAnonymous] = useState(editingPoll?.is_anonymous ?? true);
  const [allowVoteChange, setAllowVoteChange] = useState(
    editingPoll?.allow_vote_change ?? false,
  );
  const [explanation, setExplanation] = useState(editingPoll?.explanation ?? '');
  const [displayOrder, setDisplayOrder] = useState(String(editingPoll?.display_order ?? 0));
  const [options, setOptions] = useState<PollOptionInput[]>(() =>
    editingPoll && editingPoll.options.length >= 2
      ? editingPoll.options.map((o) => ({ label: o.label, is_correct: o.is_correct }))
      : DEFAULT_OPTIONS(),
  );
  const [sessions, setSessions] = useState<PublicProgramItemView[]>([]);
  const [formError, setFormError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    void listApprovedEventSessions(eventId, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.data)) {
          setSessions(res.data);
        }
      })
      .catch(() => {
        // Session link selector stays optional when program fails to load.
      });
    return () => controller.abort();
  }, [eventId]);

  const effectiveAllowMultiple =
    pollKind === 'multi_choice' || (pollKind === 'quiz' && quizAllowMultiple);

  const handleKindChange = (nextKind: PollKind) => {
    setPollKind(nextKind);
    if (nextKind !== 'quiz') {
      setOptions((prev) => prev.map((opt) => ({ ...opt, is_correct: false })));
      setExplanation('');
    }
    if (nextKind === 'single_choice') {
      setQuizAllowMultiple(false);
    }
  };

  const handleOptionLabelChange = (index: number, label: string) => {
    setOptions((prev) => prev.map((opt, idx) => (idx === index ? { ...opt, label } : opt)));
  };

  const handleOptionCorrectToggle = (index: number, checked: boolean) => {
    setOptions((prev) =>
      prev.map((opt, idx) => {
        if (!quizAllowMultiple && checked) {
          return { ...opt, is_correct: idx === index };
        }
        return idx === index ? { ...opt, is_correct: checked } : opt;
      }),
    );
  };

  const addOption = () => {
    if (options.length >= 10) return;
    setOptions((prev) => [...prev, { label: '', is_correct: false }]);
  };

  const removeOption = (index: number) => {
    if (options.length <= 2) return;
    setOptions((prev) => prev.filter((_, idx) => idx !== index));
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);

    const parsedOrder = Number.parseInt(displayOrder, 10);
    if (!Number.isFinite(parsedOrder) || parsedOrder < 0 || parsedOrder > 10_000) {
      setFormError('Display order must be between 0 and 10,000.');
      return;
    }

    if (isLockedPoll && editingPoll) {
      setSubmitting(true);
      try {
        const updated = await updateAdminEventPoll(eventId, editingPoll.id, {
          display_order: parsedOrder,
          ...(editingPoll.poll_kind === 'quiz' && !isRevealed
            ? { explanation: explanation.trim() ? explanation.trim() : null }
            : {}),
        });
        onSaved(updated, false);
      } catch (err) {
        setFormError(getFriendlyErrorMessage(err));
      } finally {
        setSubmitting(false);
      }
      return;
    }

    const trimmedQuestion = question.trim();
    if (trimmedQuestion.length < 3 || trimmedQuestion.length > 300) {
      setFormError('Poll question must be between 3 and 300 characters.');
      return;
    }

    const cleanedOptions: PollOptionInput[] = options.map((o) => ({
      label: o.label.trim(),
      is_correct: pollKind === 'quiz' ? o.is_correct : false,
    }));
    if (cleanedOptions.some((o) => o.label.length === 0)) {
      setFormError('Every poll option needs a label.');
      return;
    }
    const dedup = new Set(cleanedOptions.map((o) => o.label.toLowerCase()));
    if (dedup.size !== cleanedOptions.length) {
      setFormError('Option labels must be unique.');
      return;
    }
    if (pollKind === 'quiz') {
      const correctCount = cleanedOptions.filter((o) => o.is_correct).length;
      if (correctCount === 0 || correctCount >= cleanedOptions.length) {
        setFormError('Quizzes must mark at least 1 and fewer than all options as correct.');
        return;
      }
    }

    const parsedMax = effectiveAllowMultiple ? Number.parseInt(maxSelections, 10) : 1;
    if (
      effectiveAllowMultiple &&
      (!Number.isFinite(parsedMax) || parsedMax < 2 || parsedMax > cleanedOptions.length)
    ) {
      setFormError(`Maximum selections must be between 2 and ${cleanedOptions.length}.`);
      return;
    }

    setSubmitting(true);
    try {
      if (editingPoll) {
        const updated = await updateAdminEventPoll(eventId, editingPoll.id, {
          question: trimmedQuestion,
          description: description.trim() ? description.trim() : null,
          submission_id: submissionId ? submissionId : null,
          poll_kind: pollKind,
          allow_multiple: effectiveAllowMultiple,
          max_selections: effectiveAllowMultiple ? parsedMax : 1,
          eligibility_mode: eligibilityMode,
          is_anonymous: isAnonymous,
          results_visibility: resultsVisibility,
          allow_vote_change: allowVoteChange,
          explanation:
            pollKind === 'quiz' ? (explanation.trim() ? explanation.trim() : null) : null,
          display_order: parsedOrder,
          options: cleanedOptions,
        });
        onSaved(updated, false);
      } else {
        const created = await createAdminEventPoll(eventId, {
          question: trimmedQuestion,
          ...(description.trim() ? { description: description.trim() } : {}),
          ...(submissionId ? { submission_id: submissionId } : {}),
          poll_kind: pollKind,
          allow_multiple: effectiveAllowMultiple,
          max_selections: effectiveAllowMultiple ? parsedMax : 1,
          eligibility_mode: eligibilityMode,
          is_anonymous: isAnonymous,
          results_visibility: resultsVisibility,
          allow_vote_change: allowVoteChange,
          ...(pollKind === 'quiz' && explanation.trim()
            ? { explanation: explanation.trim() }
            : {}),
          display_order: parsedOrder,
          options: cleanedOptions,
        });
        onSaved(created, true);
      }
    } catch (err) {
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form
      id={formId}
      onSubmit={(e) => void handleSubmit(e)}
      className="ui-flex ui-flex-col ui-gap-4"
    >
      {isLockedPoll ? (
        <Alert tone="info">
          This poll has already been opened or received votes. Options, poll type, and anonymity
          are locked; you can adjust display order
          {editingPoll?.poll_kind === 'quiz' && !isRevealed
            ? ' and the pre-reveal explanation'
            : ''}
          .
        </Alert>
      ) : null}

      {formError ? <Alert tone="destructive">{formError}</Alert> : null}

      <TextInput
        id={`${formId}-question`}
        label="Question"
        required
        disabled={isLockedPoll}
        maxLength={300}
        value={question}
        onChange={(e) => setQuestion(e.target.value)}
        placeholder="Which system design tradeoff matters most at our scale?"
      />

      <TextareaField
        id={`${formId}-description`}
        label="Context note (optional)"
        disabled={isLockedPoll}
        maxLength={600}
        rows={2}
        value={description}
        onChange={(e) => setDescription(e.target.value)}
        placeholder="Optional background context displayed beneath the prompt."
      />

      <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2">
        <SelectField
          id={`${formId}-kind`}
          label="Interaction type"
          disabled={isLockedPoll}
          value={pollKind}
          onChange={(e) => handleKindChange(e.target.value as PollKind)}
        >
          <option value="single_choice">Single-choice poll</option>
          <option value="multi_choice">Multiple-choice poll</option>
          <option value="quiz">Revealable mini-quiz</option>
        </SelectField>

        <SelectField
          id={`${formId}-session`}
          label="Attach to approved talk (optional)"
          disabled={isLockedPoll}
          value={submissionId}
          onChange={(e) => setSubmissionId(e.target.value)}
        >
          <option value="">General event poll</option>
          {sessions.map((item) => (
            <option key={item.submission_id} value={item.submission_id}>
              {item.topic_title}
            </option>
          ))}
        </SelectField>

        <SelectField
          id={`${formId}-eligibility`}
          label="Voter eligibility"
          disabled={isLockedPoll}
          value={eligibilityMode}
          onChange={(e) => setEligibilityMode(e.target.value as PollEligibilityMode)}
        >
          <option value="confirmed_participants">Confirmed participants</option>
          <option value="checked_in_only">Checked-in attendees only</option>
          <option value="authenticated">Any verified signed-in user</option>
        </SelectField>

        <SelectField
          id={`${formId}-visibility`}
          label="Participant results visibility"
          disabled={isLockedPoll}
          value={resultsVisibility}
          onChange={(e) => setResultsVisibility(e.target.value as PollResultsVisibility)}
        >
          <option value="live">Live counts immediately</option>
          <option value="after_vote">Unlock after user votes</option>
          <option value="after_close">Hidden until poll closes</option>
        </SelectField>
      </div>

      <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2 items-end">
        {effectiveAllowMultiple ? (
          <TextInput
            id={`${formId}-max-sel`}
            label="Max selections per voter"
            type="number"
            min={2}
            max={Math.max(options.length, 2)}
            disabled={isLockedPoll}
            value={maxSelections}
            onChange={(e) => setMaxSelections(e.target.value)}
          />
        ) : (
          <div />
        )}

        <TextInput
          id={`${formId}-order`}
          label="Display order"
          type="number"
          min={0}
          max={10000}
          value={displayOrder}
          onChange={(e) => setDisplayOrder(e.target.value)}
        />
      </div>

      {!isLockedPoll ? (
        <div className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
          {pollKind === 'quiz' ? (
            <label className="ui-flex ui-items-center ui-gap-3 text-sm text-text-default cursor-pointer">
              <Checkbox
                checked={quizAllowMultiple}
                onCheckedChange={(checked) => setQuizAllowMultiple(checked === true)}
              />
              <span>Allow multiple answer selections on this quiz</span>
            </label>
          ) : null}

          <label className="ui-flex ui-items-center ui-gap-3 text-sm text-text-default cursor-pointer">
            <Checkbox
              checked={isAnonymous}
              onCheckedChange={(checked) => setIsAnonymous(checked === true)}
            />
            <span>Anonymous poll (never reveal voter names even to organizers)</span>
          </label>

          <label className="ui-flex ui-items-center ui-gap-3 text-sm text-text-default cursor-pointer">
            <Checkbox
              checked={allowVoteChange}
              onCheckedChange={(checked) => setAllowVoteChange(checked === true)}
            />
            <span>Allow voters to change their vote while the poll is open</span>
          </label>
        </div>
      ) : null}

      {pollKind === 'quiz' ? (
        <TextareaField
          id={`${formId}-explanation`}
          label="Post-reveal answer explanation (optional)"
          disabled={isRevealed}
          maxLength={500}
          rows={2}
          value={explanation}
          onChange={(e) => setExplanation(e.target.value)}
          placeholder="Shown to participants only after you trigger Reveal Answer."
        />
      ) : null}

      {!isLockedPoll ? (
        <div className="ui-flex ui-flex-col ui-gap-2">
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
            <span className="text-sm font-semibold text-text-strong">
              Options ({options.length}/10)
            </span>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={options.length >= 10}
              onClick={addOption}
            >
              <Plus className="size-4" aria-hidden="true" />
              Add option
            </Button>
          </div>
          {pollKind === 'quiz' ? (
            <p className="ui-m-0 text-xs text-text-muted">
              Check the correct option(s). Answer keys stay hidden from participants until reveal.
            </p>
          ) : null}

          {options.map((opt, idx) => (
            <div key={idx} className="ui-flex ui-items-center ui-gap-2">
              {pollKind === 'quiz' ? (
                <Checkbox
                  aria-label={`Mark option ${idx + 1} as correct`}
                  checked={opt.is_correct}
                  onCheckedChange={(checked) => handleOptionCorrectToggle(idx, checked === true)}
                />
              ) : null}
              <div className="flex-1 min-w-0">
                <TextInput
                  id={`${formId}-opt-${idx}`}
                  label={`Option ${idx + 1}`}
                  required
                  maxLength={160}
                  value={opt.label}
                  onChange={(e) => handleOptionLabelChange(idx, e.target.value)}
                  placeholder={`Choice ${idx + 1}`}
                />
              </div>
              <Button
                type="button"
                size="sm"
                variant="destructive-outline"
                disabled={options.length <= 2}
                aria-label={`Remove option ${idx + 1}`}
                onClick={() => removeOption(idx)}
              >
                <Trash2 className="size-4" aria-hidden="true" />
              </Button>
            </div>
          ))}
        </div>
      ) : null}
    </form>
  );
}

export function AdminPollFormModal({
  open,
  eventId,
  editingPoll,
  onClose,
  onSaved,
}: AdminPollFormModalProps) {
  const formId = useId();
  const [submitting, setSubmitting] = useState(false);

  const isLockedPoll = Boolean(
    editingPoll &&
      (editingPoll.status !== 'draft' ||
        editingPoll.opened_at !== null ||
        editingPoll.total_voters > 0),
  );
  const title = editingPoll
    ? isLockedPoll
      ? 'Edit poll display settings'
      : 'Edit draft poll'
    : 'Create live poll or quiz';

  return (
    <Modal
      open={open}
      title={title}
      onClose={onClose}
      size="lg"
      footer={
        <>
          <Button type="button" variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form={formId} variant="primary" loading={submitting}>
            {editingPoll ? 'Save changes' : 'Create draft'}
          </Button>
        </>
      }
    >
      {open ? (
        <AdminPollFormBody
          key={`${editingPoll?.id ?? 'new'}-${editingPoll?.updated_at ?? ''}`}
          formId={formId}
          eventId={eventId}
          editingPoll={editingPoll}
          setSubmitting={setSubmitting}
          onSaved={onSaved}
        />
      ) : null}
    </Modal>
  );
}
