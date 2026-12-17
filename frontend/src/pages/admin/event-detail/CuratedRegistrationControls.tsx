import { EventPersonName } from './EventListRow';
import { useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantProfileLinks } from '../../../components/admin/ApplicantProfileSummary';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { Input } from '../../../components/ui/Input';
import { Modal } from '../../../components/ui/Modal';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { apiFetch, ApiError, liftEventParticipationRestriction } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { REVIEW_NOTE_MAX, countChars } from '../../../lib/validation';

interface FinalizePreview {
  pending_count: number;
  unnotified_rejected_count: number;
  already_finalized: boolean;
}

interface PersonMatch {
  user_id: string;
  name: string;
  email: string;
  event_status: string;
  occupation_status: string | null;
  school_name: string | null;
  cloud_experience_band: string | null;
  job_title: string | null;
  linkedin_url?: string | null;
  facebook_url?: string | null;
  invalid_linkedin_url?: boolean;
  invalid_facebook_url?: boolean;
  has_active_restriction?: boolean;
}

export function CuratedRegistrationControls({
  eventId,
  eventStatus,
  startsAt,
  selectionCounts,
  onUpdated,
}: {
  eventId: string;
  eventStatus: string;
  startsAt?: string;
  selectionCounts?: {
    approved: number | null;
    pending: number | null;
    capacity: number | null;
  };
  onUpdated: () => Promise<void>;
}) {
  const user = useSafeAuthUser();
  const isGlobalAdmin = user?.role === 'admin';
  const [nowMs] = useState(() => Date.now());
  const canFinalize = eventStatus === 'published';
  const canAdd = canFinalize && (startsAt === undefined || Date.parse(startsAt) > nowMs);
  const liftFieldId = useId();
  const liftTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const liftCancelBtnRef = useRef<HTMLButtonElement | null>(null);

  const [finalizePreview, setFinalizePreview] = useState<FinalizePreview | null>(null);
  const [rejectPending, setRejectPending] = useState(false);
  const [finalizeError, setFinalizeError] = useState<string | null>(null);
  const [finalizeBusy, setFinalizeBusy] = useState(false);
  const [previewBusy, setPreviewBusy] = useState(false);
  const finalizeInFlight = useRef(false);
  const [finalizeSuccess, setFinalizeSuccess] = useState<string | null>(null);
  const finalizeHeadingId = useId();
  const finalizeCancelRef = useRef<HTMLButtonElement | null>(null);
  const [query, setQuery] = useState('');
  const [matches, setMatches] = useState<PersonMatch[]>([]);
  const [lookupBusy, setLookupBusy] = useState(false);
  const [lookupError, setLookupError] = useState<string | null>(null);
  const [selected, setSelected] = useState<PersonMatch | null>(null);
  const [confirmOverLimit, setConfirmOverLimit] = useState(false);
  const [addBusy, setAddBusy] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  const [liftTarget, setLiftTarget] = useState<PersonMatch | null>(null);
  const [liftReason, setLiftReason] = useState('');
  const [liftReasonError, setLiftReasonError] = useState<string | null>(null);
  const [liftBusy, setLiftBusy] = useState(false);
  const [liftSubmitError, setLiftSubmitError] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);

  const previewFinalize = async () => {
    setPreviewBusy(true);
    setFinalizeError(null);
    setFinalizeSuccess(null);
    setRejectPending(false);
    try {
      setFinalizePreview(await apiFetch<FinalizePreview>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/finalize-preview`,
      ));
    } catch (error) {
      setFinalizeError(getFriendlyErrorMessage(error));
    } finally {
      setPreviewBusy(false);
    }
  };

  const submitFinalize = async () => {
    if (finalizeInFlight.current) return;
    finalizeInFlight.current = true;
    setFinalizeBusy(true);
    setFinalizeError(null);
    try {
      await apiFetch(`/api/v1/admin/events/${encodeURIComponent(eventId)}/finalize`, {
        method: 'POST',
        body: { reject_all_pending: rejectPending },
      });
      await onUpdated();
      setFinalizePreview(null);
      setFinalizeSuccess(rejectPending
        ? 'The event was finalized and pending applications were rejected and notified.'
        : 'The event was finalized. Pending applications remain unchanged.');
    } catch (error) {
      setFinalizeError(getFriendlyErrorMessage(error));
    } finally {
      finalizeInFlight.current = false;
      setFinalizeBusy(false);
    }
  };

  const searchPeople = async () => {
    setLookupBusy(true);
    setLookupError(null);
    setSuccess(null);
    try {
      const result = await apiFetch<{ data: PersonMatch[] }>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/people-lookup`,
        { query: { q: query.trim() } },
      );
      setMatches(result.data);
    } catch (error) {
      setLookupError(getFriendlyErrorMessage(error));
    } finally {
      setLookupBusy(false);
    }
  };

  const addAttendee = async () => {
    if (!selected) return;
    setAddBusy(true);
    setAddError(null);
    try {
      await apiFetch(`/api/v1/admin/events/${encodeURIComponent(eventId)}/attendees`, {
        method: 'POST',
        body: { user_id: selected.user_id, confirm_over_limit: confirmOverLimit },
      });
      await onUpdated();
      setSuccess(`${selected.name} was added as an attendee.`);
      setSelected(null);
      setConfirmOverLimit(false);
      setMatches((current) => current.map((person) => person.user_id === selected.user_id
        ? { ...person, event_status: 'registered' }
        : person));
    } catch (error) {
      if (error instanceof ApiError && error.code === 'confirmation_required' && !confirmOverLimit) {
        setConfirmOverLimit(true);
      } else {
        setAddError(getFriendlyErrorMessage(error));
      }
    } finally {
      setAddBusy(false);
    }
  };

  const handleLiftSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!liftTarget) return;
    setLiftSubmitError(null);
    if (liftReason.includes('\0')) {
      setLiftReasonError('The reason contains invalid characters.');
      liftTextareaRef.current?.focus();
      return;
    }
    const trimmed = liftReason.trim();
    const len = countChars(trimmed);
    if (len < 1 || len > REVIEW_NOTE_MAX) {
      setLiftReasonError(`Enter a justification between 1 and ${REVIEW_NOTE_MAX} characters.`);
      liftTextareaRef.current?.focus();
      return;
    }
    setLiftReasonError(null);
    setLiftBusy(true);
    try {
      await liftEventParticipationRestriction(eventId, liftTarget.user_id, trimmed);
      setMatches((current) =>
        current.map((person) =>
          person.user_id === liftTarget.user_id
            ? { ...person, has_active_restriction: false }
            : person,
        ),
      );
      setSuccess(`Self-service restriction lifted for ${liftTarget.name}.`);
      setLiftTarget(null);
      setLiftReason('');
      await onUpdated();
    } catch (error) {
      const fields = extractFieldErrors(error);
      if (fields.reason) setLiftReasonError(fields.reason);
      setLiftSubmitError(getFriendlyErrorMessage(error));
    } finally {
      setLiftBusy(false);
    }
  };

  const capacity = selectionCounts?.capacity;
  const capacityLabel = capacity == null ? 'Unavailable' : capacity === 0 ? 'Unlimited' : capacity;

  return (
    <div className="grid gap-4">
      <Card compact className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <p className="ui-m-0 text-sm text-text-muted">
            {canAdd ? 'Find people to add as attendees or lift participation restrictions.' : 'Find people with participation restrictions.'}
          </p>
        </div>

        {success ? <Alert tone="success">{success}</Alert> : null}
        {lookupError ? <Alert tone="destructive">{lookupError}</Alert> : null}
        {addError ? <Alert tone="destructive">{addError}</Alert> : null}

        <div className="ui-flex flex-col ui-gap-3 sm:flex-row">
          <Input
            aria-label={canAdd ? "Find a person to add as an attendee" : "Find a person with a participation restriction"}
            placeholder="Search by name or email"
            maxLength={100}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === 'Enter') { event.preventDefault(); void searchPeople(); } }}
          />
          <Button variant="secondary" loading={lookupBusy} onClick={() => void searchPeople()}>Search people</Button>
        </div>

        {matches.length > 0 ? <ul className="ui-m-0 grid max-h-64 list-none gap-2 overflow-y-auto p-1" aria-label="People results" tabIndex={0}>
          {matches.map((person) => {
            const isAlreadyRegistered = person.event_status === 'registered';
            const isApprovedSpeaker = person.event_status === 'speaker_approved';
            const hasRestriction = Boolean(person.has_active_restriction);
            return <li key={person.user_id} className="flex flex-col items-start justify-between gap-2 rounded-md border border-solid border-border-hairline p-2.5 sm:flex-row sm:items-center">
              <div className="min-w-0 flex-1">
                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  <strong className="min-w-0"><EventPersonName id={person.user_id} name={person.name} /></strong>
                  {hasRestriction ? <Badge tone="destructive">Restricted</Badge> : null}
                </div>
                <div className="truncate text-sm text-text-muted" title={person.email}>{person.email}</div>
                <details className="text-xs text-text-muted">
                  <summary className="min-h-control-sm cursor-pointer py-2">Participation details</summary>
                  <div className="wrap-anywhere">{[person.occupation_status, person.school_name, person.job_title, person.cloud_experience_band ? `Cloud experience: ${person.cloud_experience_band}` : null].filter(Boolean).join(' | ')}</div>
                  <div>Current event status: {person.event_status.replaceAll('_', ' ')}</div>
                  <ApplicantProfileLinks applicant={person} />
                </details>
              </div>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                {hasRestriction && isGlobalAdmin ? (
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => {
                      setLiftTarget(person);
                      setLiftReason('');
                      setLiftReasonError(null);
                      setLiftSubmitError(null);
                    }}
                  >
                    Lift restriction
                  </Button>
                ) : null}
                {canAdd ? (isAlreadyRegistered
                  ? <span className="text-xs text-text-muted">Already attending</span>
                  : isApprovedSpeaker ? <span className="text-xs text-text-muted">Approved speaker</span>
                  : <Button variant="secondary" size="sm" onClick={() => { setSelected(person); setConfirmOverLimit(false); setAddError(null); }}>Add as attendee</Button>) : null}
              </div>
            </li>;
          })}
        </ul> : null}

      </Card>

      {canFinalize ? (
        <Card compact className="ui-flex ui-flex-col ui-gap-3">
          <section aria-labelledby={finalizeHeadingId} className="grid gap-3">
            <h3 id={finalizeHeadingId} className="m-0 text-base font-semibold">Finalize attendee selection</h3>
            <dl className="m-0 flex flex-wrap gap-x-6 gap-y-2 text-sm">
              <div><dt>Approved</dt><dd className="m-0 font-mono">{selectionCounts?.approved ?? 'Unavailable'}</dd></div>
              <div><dt>Pending</dt><dd className="m-0 font-mono">{selectionCounts?.pending ?? 'Unavailable'}</dd></div>
              <div><dt>Capacity</dt><dd className="m-0 font-mono">{capacityLabel}</dd></div>
            </dl>
            {finalizeSuccess ? <Alert tone="success">{finalizeSuccess}</Alert> : null}
            {!finalizePreview && finalizeError ? <Alert tone="destructive">{finalizeError}</Alert> : null}
            <div>
              <Button variant="outline" loading={previewBusy} onClick={() => void previewFinalize()}>
                Finalize selection
              </Button>
            </div>
          </section>
        </Card>
      ) : null}

      <Modal
        open={Boolean(finalizePreview)}
        title="Finalize attendee selection"
        onClose={() => { if (!finalizeBusy) { setFinalizePreview(null); setFinalizeError(null); } }}
        initialFocusRef={finalizeCancelRef}
        footer={<>
          <Button ref={finalizeCancelRef} variant="secondary" disabled={finalizeBusy} onClick={() => { setFinalizePreview(null); setFinalizeError(null); }}>Cancel</Button>
          <Button loading={finalizeBusy} onClick={() => void submitFinalize()}>{finalizePreview?.already_finalized ? 'Process pending notifications' : 'Finalize event'}</Button>
        </>}
      >
        {finalizePreview ? <div className="ui-flex ui-flex-col ui-gap-4">
          {finalizeError ? <Alert tone="destructive">{finalizeError}</Alert> : null}
          <p className="ui-m-0">There are <strong>{finalizePreview.pending_count}</strong> pending attendee applications and <strong>{finalizePreview.unnotified_rejected_count}</strong> rejected applications awaiting notification.</p>
          <label className="ui-flex ui-items-start ui-gap-3 text-sm">
            <input type="checkbox" checked={rejectPending} disabled={finalizeBusy} onChange={(event) => setRejectPending(event.target.checked)} />
            <span>Reject all pending applications now and send the applicants their decision emails.</span>
          </label>
          <p role="status" className="ui-m-0">
            Decision emails to send: <strong>{finalizePreview.unnotified_rejected_count + (rejectPending ? finalizePreview.pending_count : 0)}</strong>
          </p>
          {!rejectPending && finalizePreview.pending_count > 0 ? <Alert tone="info">Pending applications will stay pending. You can review or add attendees and finalize again later.</Alert> : null}
        </div> : null}
      </Modal>

      <Modal
        open={Boolean(selected)}
        title={confirmOverLimit ? 'Confirm over-capacity addition' : 'Add attendee'}
        onClose={() => { if (!addBusy) { setSelected(null); setConfirmOverLimit(false); } }}
        footer={<>
          <Button variant="secondary" disabled={addBusy} onClick={() => { setSelected(null); setConfirmOverLimit(false); }}>Cancel</Button>
          <Button loading={addBusy} onClick={() => void addAttendee()}>{confirmOverLimit ? 'Confirm and add attendee' : 'Add attendee'}</Button>
        </>}
      >
        {selected ? <div className="ui-flex ui-flex-col ui-gap-3">
          <p className="ui-m-0">Add <strong>{selected.name}</strong> ({selected.email}) as an approved attendee and send the admission email.</p>
          {selected.has_active_restriction ? (
            <Alert tone="warning">
              This user has an active self-service restriction. Adding them manually admits them without automatically lifting their restriction.
            </Alert>
          ) : null}
          {confirmOverLimit ? <Alert tone="warning">This addition exceeds the event target or venue limit. Confirm only if the organizers accept the over-capacity warning.</Alert> : null}
        </div> : null}
      </Modal>

      <Modal
        open={Boolean(liftTarget)}
        title="Lift self-service restriction"
        onClose={() => { if (!liftBusy) setLiftTarget(null); }}
        initialFocusRef={liftCancelBtnRef}
      >
        {liftTarget ? (
          <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleLiftSubmit} noValidate>
            <p className="ui-m-0 text-sm text-text-default">
              Restore self-service application access for <strong>{liftTarget.name}</strong> ({liftTarget.email}) on this event.
            </p>
            {liftSubmitError ? <Alert tone="destructive">{liftSubmitError}</Alert> : null}
            <TextareaField
              ref={liftTextareaRef}
              id={liftFieldId}
              name="lift_reason"
              label="Justification"
              required
              rows={3}
              maxLength={REVIEW_NOTE_MAX}
              placeholder="Explain why the restriction is being lifted..."
              value={liftReason}
              error={liftReasonError ?? undefined}
              hint="Recorded in the admin audit log (1 to 1,000 characters)."
              persistentHint
              aria-invalid={liftReasonError ? 'true' : 'false'}
              onChange={(event) => {
                const next = event.target.value;
                setLiftReason(next);
                if (liftReasonError && !next.includes('\0') && countChars(next.trim()) > 0 && countChars(next.trim()) <= REVIEW_NOTE_MAX) {
                  setLiftReasonError(null);
                }
              }}
              onBlur={() => {
                if (liftReason.length > 0 && countChars(liftReason.trim()) === 0) {
                  setLiftReasonError(`Enter a justification between 1 and ${REVIEW_NOTE_MAX} characters.`);
                }
              }}
            />
            <div className="ui-flex ui-flex-wrap ui-justify-end ui-gap-2 pt-2">
              <Button
                ref={liftCancelBtnRef}
                type="button"
                variant="secondary"
                disabled={liftBusy}
                onClick={() => setLiftTarget(null)}
              >
                Cancel
              </Button>
              <Button type="submit" variant="primary" loading={liftBusy} disabled={liftBusy}>
                Confirm lift restriction
              </Button>
            </div>
          </form>
        ) : null}
      </Modal>
    </div>
  );
}
