import { useEffect, useId, useState } from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2 } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Badge } from '../../../components/ui/Card';
import { Input } from '../../../components/ui/Input';
import { ApiError, apiFetch } from '../../../lib/api';
import { getCheckInErrorMessage, getFriendlyErrorMessage, isUncertainCheckInError } from '../../../lib/errors';
import { formatEventDateTime, registrationStatusLabel, speakerApplicationStatusLabel } from '../../../lib/format';
import { participationRoleLabel } from '../../../lib/tickets';
import type { CheckInGuestView } from '../../../types/generated/CheckInGuestView';
import type { CheckInGuestsResponse } from '../../../types/generated/CheckInGuestsResponse';
import { ParticipantName } from './ParticipantName';
import type { AdminCheckInModel } from './useAdminCheckIn';

type SearchResult = { query: string } & ({ guests: CheckInGuestView[] } | { error: string });
type Feedback = { kind: 'success' | 'duplicate' | 'error'; message: string };

const CONNECTION_REQUIRED = 'Guest search needs a connection.';
const FEEDBACK_STYLE = {
  success: { icon: CheckCircle2, color: 'border-status-success-border bg-status-success-surface' },
  duplicate: { icon: AlertTriangle, color: 'border-status-warning-border bg-status-warning-surface' },
  error: { icon: AlertCircle, color: 'border-status-error-ring bg-status-error-surface text-status-error-text' },
};

export function GuestSearchPanel({ eventId, model }: { eventId: string; model: AdminCheckInModel }) {
  const { isGlobalAdmin, isOffline, submitting, submitGuest } = model;
  const headingId = useId();
  const inputId = useId();
  const hintId = useId();
  const [query, setQuery] = useState('');
  const [result, setResult] = useState<SearchResult | null>(null);
  const [searchRevision, setSearchRevision] = useState(0);
  const [rejectedGuestIds, setRejectedGuestIds] = useState<string[]>([]);
  const [admittingId, setAdmittingId] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const trimmedQuery = query.trim();
  const canSearch = !isOffline && [...trimmedQuery].length >= 2;
  const currentResult = canSearch && result?.query === trimmedQuery ? result : null;

  useEffect(() => {
    if (!canSearch) return;

    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      try {
        const response = await apiFetch<CheckInGuestsResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-in/guests`,
          { query: { q: trimmedQuery }, signal: controller.signal, maxAttempts: 1 },
        );
        if (!controller.signal.aborted) setResult({ query: trimmedQuery, guests: response.data });
      } catch (error) {
        if (!controller.signal.aborted) {
          setResult({ query: trimmedQuery, error: isUncertainCheckInError(error) ? CONNECTION_REQUIRED : getFriendlyErrorMessage(error) });
        }
      }
    }, 250);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [canSearch, eventId, searchRevision, trimmedQuery]);

  async function admit(guest: CheckInGuestView) {
    setAdmittingId(guest.id);
    setFeedback(null);
    try {
      const response = await submitGuest(eventId, guest.id);
      if (!response) return;
      const checkedInAt = response.check_in.checked_in_at;
      const isNew = response.result === 'checked_in';
      setResult((current) => current && 'guests' in current
        ? { ...current, guests: current.guests.map((row) => row.id === guest.id
          ? { ...row, eligible: false, checked_in_at: checkedInAt }
          : row) }
        : current);
      setFeedback({
        kind: isNew ? 'success' : 'duplicate',
        message: `${response.participant.name} ${isNew ? 'checked in' : 'was already checked in'} at ${formatEventDateTime(checkedInAt)}`,
      });
    } catch (error) {
      const uncertain = !(error instanceof ApiError) || isUncertainCheckInError(error);
      if (!uncertain) {
        setRejectedGuestIds((ids) => [...ids, guest.id]);
      }
      if (error instanceof ApiError && error.status === 409 && error.code === 'participation_ineligible') {
        setSearchRevision((revision) => revision + 1);
      }
      setFeedback({
        kind: 'error',
        message: uncertain
          ? 'Check-in result not confirmed. Try again for the same guest.'
          : getCheckInErrorMessage(error),
      });
    } finally {
      setAdmittingId(null);
    }
  }

  const guests = currentResult && 'guests' in currentResult ? currentResult.guests : [];
  let searchStatus = 'Enter at least 2 characters.';
  if (isOffline) searchStatus = CONNECTION_REQUIRED;
  else if (canSearch) {
    if (!currentResult) searchStatus = 'Searching guests…';
    else if ('error' in currentResult) searchStatus = currentResult.error;
    else if (guests.length === 0) searchStatus = 'No guests found.';
    else if (guests.length === 20) searchStatus = 'Showing 20 guests. Refine the search to narrow the list.';
    else searchStatus = `${guests.length} ${guests.length === 1 ? 'guest' : 'guests'} found.`;
  }
  const feedbackStyle = feedback ? FEEDBACK_STYLE[feedback.kind] : null;
  const FeedbackIcon = feedbackStyle?.icon;

  return (
    <section aria-labelledby={headingId} className="ui-flex min-w-0 ui-flex-col ui-gap-3 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4">
      <h3 id={headingId} className="ui-m-0 text-lg ui-font-semibold text-text-strong">Find guest</h3>
      <div className="ui-flex ui-flex-col ui-gap-2">
        <label htmlFor={inputId} className="ui-text-sm ui-font-medium text-text-strong">Name or email</label>
        <Input
          id={inputId}
          type="search"
          className="min-h-control-lg"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          maxLength={100}
          value={query}
          disabled={isOffline || admittingId !== null}
          aria-describedby={hintId}
          onChange={(event) => {
            if (event.target.value.trim() !== trimmedQuery) {
              setResult(null);
              setRejectedGuestIds([]);
              setFeedback(null);
            }
            setQuery(event.target.value);
          }}
        />
        <p id={hintId} role="status" className="ui-m-0 ui-text-sm text-text-muted">
          {searchStatus}
        </p>
      </div>
      {feedback && feedbackStyle && FeedbackIcon ? (
        <div
          role={feedback.kind === 'error' ? 'alert' : 'status'}
          className={`ui-flex ui-items-start ui-gap-2 rounded-md border border-solid p-3 ui-text-sm ${feedbackStyle.color}`}
        >
          <FeedbackIcon className="size-5 shrink-0" aria-hidden="true" />
          <strong className="min-w-0 break-words">{feedback.message}</strong>
        </div>
      ) : null}
      {guests.length > 0 ? (
        <ul role="list" aria-label="Matching guests" tabIndex={0} className="ui-m-0 flex max-h-80 list-none flex-col gap-2 overflow-y-auto p-0 focus-visible:shadow-focus">
          {guests.map((guest) => (
            <li key={guest.id} className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-solid border-border-hairline p-2">
              <div className="min-w-0 ui-flex-1">
                <ParticipantName name={guest.name} userId={isGlobalAdmin ? guest.user_id : undefined} />
                <div className="break-all ui-text-sm text-text-muted">{guest.email}</div>
                <div className="ui-mt-2 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  <Badge tone="outline">{participationRoleLabel(guest.type)}</Badge>
                  <span className="ui-text-sm text-text-muted">
                    {guest.type === 'attendee' ? registrationStatusLabel(guest.status) : speakerApplicationStatusLabel(guest.status)}
                  </span>
                </div>
                {guest.checked_in_at ? (
                  <div className="ui-mt-2 ui-text-sm text-text-muted">
                    Checked in at <time dateTime={guest.checked_in_at}>{formatEventDateTime(guest.checked_in_at)}</time>
                  </div>
                ) : null}
              </div>
              {guest.eligible && !guest.checked_in_at && !rejectedGuestIds.includes(guest.id) ? (
                <Button
                  size="lg"
                  disabled={submitting}
                  loading={admittingId === guest.id}
                  aria-label={`Check in ${guest.name}`}
                  onClick={() => void admit(guest)}
                >
                  Check in
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
