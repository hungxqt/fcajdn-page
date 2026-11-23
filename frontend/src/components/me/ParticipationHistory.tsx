import { useState } from 'react';
import { ChevronDown, ChevronUp } from 'lucide-react';
import { Link } from 'react-router-dom';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { RegistrationView, TicketView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { StatusBadge } from '../ui/status-badge';

export function ParticipationHistory({ registrations }: { registrations: RegistrationView[] }) {
  // A row closed because it became a speaker role is not an attendee ticket; the speaker ticket lives in My proposals.
  const history = registrations
    .filter((item) => item.closed_reason !== 'converted_to_speaker')
    .filter((item) => new Date(item.event.ends_at).getTime() < Date.now())
    .sort((a, b) => new Date(b.event.ends_at).getTime() - new Date(a.event.ends_at).getTime());
  const [openId, setOpenId] = useState<string | null>(null);
  const [tickets, setTickets] = useState<Record<string, TicketView | null>>({});
  const [loadingId, setLoadingId] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});

  const toggle = async (registration: RegistrationView) => {
    if (openId === registration.id) {
      setOpenId(null);
      return;
    }
    setOpenId(registration.id);
    if (Object.prototype.hasOwnProperty.call(tickets, registration.id)) return;
    setLoadingId(registration.id);
    setErrors((current) => ({ ...current, [registration.id]: '' }));
    try {
      const ticket = await apiFetch<TicketView>(`/api/v1/me/participations/${encodeURIComponent(registration.id)}/ticket`);
      setTickets((current) => ({ ...current, [registration.id]: ticket }));
    } catch (error) {
      if (error instanceof ApiError && error.code === 'ticket_not_issued') {
        setTickets((current) => ({ ...current, [registration.id]: null }));
      } else {
        setErrors((current) => ({ ...current, [registration.id]: getFriendlyErrorMessage(error) }));
      }
    } finally {
      setLoadingId(null);
    }
  };

  if (history.length === 0) {
    return (
      <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
        <h2 className="m-0 text-lg font-semibold text-text-strong">No participation history yet.</h2>
        <Button asChild className="[margin-top:var(--spacing-5)]"><Link to="/events">Browse events</Link></Button>
      </div>
    );
  }

  return (
    <ul className="m-0 grid list-none ui-gap-3 p-0">
      {history.map((registration) => {
        const expanded = openId === registration.id;
        const ticket = tickets[registration.id];
        return (
          <li key={registration.id} className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
            <div className="grid ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
              <div className="min-w-0">
                <Link to={`/events/${registration.event.id}`} className="ui-flex min-h-7 ui-items-center break-words font-semibold text-text-strong outline-none hover:underline focus-visible:shadow-focus">{registration.event.title}</Link>
                <div className="ui-mt-2 font-mono text-sm tabular-nums text-text-subtle">{formatEventDateTime(registration.event.ends_at)}</div>
              </div>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
                <StatusBadge
                  status={registration.status}
                  effectiveStatus={registration.effective_status}
                  checkedInAt={ticket?.checked_in_at}
                  eventEndsAt={registration.event.ends_at}
                />
                <Button variant="outline" size="sm" aria-expanded={expanded} onClick={() => void toggle(registration)}>
                  {expanded ? <ChevronUp className="size-ext-16" aria-hidden="true" /> : <ChevronDown className="size-ext-16" aria-hidden="true" />}
                  {expanded ? 'Hide details' : 'View ticket'}
                </Button>
              </div>
            </div>
            {expanded ? (
              <div className="ui-mt-4 border-0 border-t border-solid border-border-hairline pt-4 text-sm text-text-muted">
                {loadingId === registration.id ? (
                  <span role="status">Loading check-in record…</span>
                ) : errors[registration.id] ? (
                  <Alert tone="destructive">Could not load the check-in record. {errors[registration.id]}</Alert>
                ) : ticket?.checked_in_at ? (
                  <span className="font-mono tabular-nums text-text-strong">Checked in at {formatEventDateTime(ticket.checked_in_at)} (GMT+7)</span>
                ) : ticket === null ? (
                  <span>Ticket not issued.</span>
                ) : (
                  <span>No check-in record</span>
                )}
              </div>
            ) : null}
          </li>
        );
      })}
    </ul>
  );
}
