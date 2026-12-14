import { CheckCircle2, EyeOff, Lock, ShieldCheck, Sparkles, UserCheck } from 'lucide-react';
import { useId, useMemo, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { castPollVote } from '../../lib/livePollsApi';
import type { PublicEventPollView } from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';

export interface LivePollCardProps {
  eventId: string;
  poll: PublicEventPollView;
  loginHref: string;
  onVoteRecorded: (updatedPoll: PublicEventPollView, message: string) => void;
}

function ineligibilityCopy(reason: string | null): string | null {
  switch (reason) {
    case 'sign_in_required':
      return 'Sign in with your verified community account to vote.';
    case 'email_not_verified':
      return 'Verify your email address before casting a vote.';
    case 'registration_required':
      return 'Confirmed event registration is required to participate in this poll.';
    case 'check_in_required':
      return 'Check in at the venue before voting in this poll.';
    default:
      return null;
  }
}

function eligibilityBadgeLabel(mode: PublicEventPollView['eligibility_mode']): string {
  switch (mode) {
    case 'checked_in_only':
      return 'Checked-in attendees';
    case 'confirmed_participants':
      return 'Confirmed attendees';
    case 'authenticated':
      return 'Signed-in members';
  }
}

export function LivePollCard({ eventId, poll, loginHref, onVoteRecorded }: LivePollCardProps) {
  const headingId = useId();
  const groupName = useId();

  const [selectedIds, setSelectedIds] = useState<string[]>(poll.my_selected_option_ids);
  const [editingVote, setEditingVote] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [statusNote, setStatusNote] = useState<string | null>(null);

  const hasVoted = poll.my_selected_option_ids.length > 0;
  const isRevealed = Boolean(poll.answer_revealed_at);
  const canSubmitOrUpdate = poll.status === 'open' && !isRevealed && poll.viewer_can_vote;
  const showVotingControls =
    poll.status === 'open' && !isRevealed && (canSubmitOrUpdate && (!hasVoted || editingVote));

  const selectionsUnchanged = useMemo(() => {
    if (selectedIds.length !== poll.my_selected_option_ids.length) return false;
    const serverSet = new Set(poll.my_selected_option_ids);
    return selectedIds.every((id) => serverSet.has(id));
  }, [poll.my_selected_option_ids, selectedIds]);

  const toggleOption = (optionId: string) => {
    setSubmitError(null);
    setStatusNote(null);
    if (!poll.allow_multiple) {
      setSelectedIds([optionId]);
      return;
    }
    setSelectedIds((prev) => {
      if (prev.includes(optionId)) {
        return prev.filter((id) => id !== optionId);
      }
      if (prev.length >= poll.max_selections) {
        return prev;
      }
      return [...prev, optionId];
    });
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (selectedIds.length === 0 || submitting || !canSubmitOrUpdate) return;
    setSubmitting(true);
    setSubmitError(null);
    setStatusNote(null);
    try {
      const res = await castPollVote(eventId, poll.id, { option_ids: selectedIds });
      const msg = res.vote_updated ? 'Vote updated.' : 'Vote recorded.';
      setEditingVote(false);
      setStatusNote(msg);
      onVoteRecorded(res.poll, msg);
    } catch (err) {
      setSubmitError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const ineligibleMessage =
    poll.status === 'open' && !poll.viewer_can_vote && !hasVoted
      ? ineligibilityCopy(poll.viewer_ineligible_reason)
      : null;

  const progressMax = Math.max(poll.total_voters ?? 0, 1);

  return (
    <Card compact aria-labelledby={headingId} data-poll-id={poll.id}>
      <div className="poll-card-header">
        <div className="poll-meta-row">
          {poll.status === 'open' ? (
            <Badge tone="ink">
              <Sparkles className="size-3.5" aria-hidden="true" />
              Open
            </Badge>
          ) : (
            <Badge tone="outline">
              <Lock className="size-3.5" aria-hidden="true" />
              Closed
            </Badge>
          )}
          {poll.poll_kind === 'quiz' ? <Badge tone="outline">Mini-quiz</Badge> : null}
          {isRevealed ? (
            <Badge tone="neutral">
              <CheckCircle2 className="size-3.5" aria-hidden="true" />
              Answer revealed
            </Badge>
          ) : null}
          <Badge tone="neutral">
            {poll.is_anonymous ? (
              <>
                <EyeOff className="size-3.5" aria-hidden="true" />
                Anonymous
              </>
            ) : (
              <>
                <UserCheck className="size-3.5" aria-hidden="true" />
                Identified
              </>
            )}
          </Badge>
          {poll.session_title ? <Badge tone="neutral">Talk: {poll.session_title}</Badge> : null}
        </div>
        <span className="text-xs text-text-muted">
          {eligibilityBadgeLabel(poll.eligibility_mode)}
          {poll.total_voters !== null ? ` · ${poll.total_voters} votes` : ''}
        </span>
      </div>

      <h3 id={headingId} className="ui-m-0 ui-mt-3 text-base font-semibold text-text-strong">
        {poll.question}
      </h3>
      {poll.description ? (
        <p className="ui-m-0 ui-mt-1 text-sm text-text-muted">{poll.description}</p>
      ) : null}

      {poll.poll_kind === 'multi_choice' || (poll.poll_kind === 'quiz' && poll.allow_multiple) ? (
        <p className="ui-m-0 ui-mt-2 text-xs font-medium text-text-muted">
          Select up to {poll.max_selections} {poll.max_selections === 1 ? 'option' : 'options'}
          {showVotingControls ? ` (${selectedIds.length}/${poll.max_selections} selected)` : ''}.
        </p>
      ) : null}

      {ineligibleMessage ? (
        <Alert
          tone="info"
          className="ui-mt-3"
          action={
            poll.viewer_ineligible_reason === 'sign_in_required' ? (
              <Button asChild size="sm" variant="primary">
                <Link to={loginHref}>Sign in to vote</Link>
              </Button>
            ) : undefined
          }
        >
          {ineligibleMessage}
        </Alert>
      ) : null}

      {showVotingControls ? (
        <form onSubmit={(e) => void handleSubmit(e)} className="ui-mt-3">
          <fieldset className="poll-options-fieldset">
            <legend className="sr-only">{poll.question}</legend>
            {poll.options.map((opt) => {
              const checked = selectedIds.includes(opt.id);
              const atLimit =
                poll.allow_multiple && !checked && selectedIds.length >= poll.max_selections;
              return (
                <label key={opt.id} className="poll-option-choice">
                  <input
                    type={poll.allow_multiple ? 'checkbox' : 'radio'}
                    name={poll.allow_multiple ? undefined : groupName}
                    value={opt.id}
                    checked={checked}
                    disabled={submitting || atLimit}
                    onChange={() => toggleOption(opt.id)}
                  />
                  <span className="flex-1 text-sm font-medium text-text-strong">{opt.label}</span>
                </label>
              );
            })}
          </fieldset>

          {submitError ? (
            <Alert tone="destructive" className="ui-mt-3">
              {submitError}
            </Alert>
          ) : null}

          <div className="poll-submit-bar">
            <span className="text-xs text-text-muted">
              {poll.is_anonymous
                ? 'Anonymous to organizers and attendees; your account prevents duplicate votes.'
                : 'Your name is visible to event organizers on this poll.'}
            </span>
            <div className="ui-flex ui-items-center ui-gap-2">
              {editingVote ? (
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={submitting}
                  onClick={() => {
                    setEditingVote(false);
                    setSelectedIds(poll.my_selected_option_ids);
                    setSubmitError(null);
                  }}
                >
                  Cancel
                </Button>
              ) : null}
              <Button
                type="submit"
                size="sm"
                variant="primary"
                loading={submitting}
                disabled={selectedIds.length === 0 || (editingVote && selectionsUnchanged)}
              >
                {hasVoted ? 'Update vote' : 'Submit vote'}
              </Button>
            </div>
          </div>
        </form>
      ) : (
        <div className="ui-mt-3 ui-flex ui-flex-col ui-gap-2">
          {poll.options.map((opt) => {
            const isSelected = poll.my_selected_option_ids.includes(opt.id);
            const isCorrect = opt.is_correct === true;
            const rowClass = [
              'poll-option-result-row',
              isCorrect ? 'is-correct' : '',
              isSelected ? 'is-selected' : '',
            ]
              .filter(Boolean)
              .join(' ');
            return (
              <div key={opt.id} className={rowClass}>
                <div className="poll-option-result-head">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 min-w-0">
                    <span className="text-sm font-medium text-text-strong">{opt.label}</span>
                    {isSelected ? (
                      <Badge tone="ink">
                        <ShieldCheck className="size-3.5" aria-hidden="true" />
                        Your pick
                      </Badge>
                    ) : null}
                    {isCorrect ? (
                      <Badge tone="neutral">
                        <CheckCircle2 className="size-3.5" aria-hidden="true" />
                        Correct answer
                      </Badge>
                    ) : null}
                  </div>
                  {poll.results_visible && opt.vote_count !== null && opt.vote_pct !== null ? (
                    <span className="poll-option-stats text-xs font-semibold text-text-strong">
                      {opt.vote_count} ({opt.vote_pct.toFixed(0)}%)
                    </span>
                  ) : null}
                </div>
                {poll.results_visible ? (
                  <progress
                    className="poll-result-progress"
                    value={opt.vote_count ?? 0}
                    max={progressMax}
                    aria-label={`${opt.label}: ${opt.vote_pct ?? 0}%`}
                  />
                ) : null}
              </div>
            );
          })}

          {!poll.results_visible ? (
            <p className="ui-m-0 text-xs text-text-muted">
              {poll.results_visibility === 'after_close'
                ? 'Results will appear once this poll closes.'
                : 'Results unlock as soon as you cast your vote or the poll closes.'}
            </p>
          ) : null}

          {hasVoted && poll.status === 'open' && !isRevealed ? (
            <div className="poll-submit-bar">
              <span className="text-xs text-text-muted">
                {poll.is_anonymous
                  ? 'Anonymous vote recorded.'
                  : 'Your vote is visible to organizers.'}
              </span>
              {poll.allow_vote_change ? (
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    setSelectedIds(poll.my_selected_option_ids);
                    setEditingVote(true);
                    setSubmitError(null);
                    setStatusNote(null);
                  }}
                >
                  Change vote
                </Button>
              ) : null}
            </div>
          ) : null}
        </div>
      )}

      {statusNote ? (
        <Alert tone="success" className="ui-mt-3">
          {statusNote}
        </Alert>
      ) : null}

      {isRevealed ? (
        <div className="ui-mt-3 ui-flex ui-flex-col ui-gap-2">
          {poll.my_vote_is_correct === true ? (
            <Alert tone="success">You picked the exact correct quiz answer!</Alert>
          ) : poll.my_vote_is_correct === false ? (
            <Alert tone="info">The correct answer is highlighted above.</Alert>
          ) : null}
          {poll.explanation ? (
            <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3 text-sm text-text-default">
              <strong className="font-semibold text-text-strong">Explanation: </strong>
              {poll.explanation}
            </div>
          ) : null}
        </div>
      ) : null}
    </Card>
  );
}
