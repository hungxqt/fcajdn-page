import { eventDateKey } from './eventFormat';
import { submissionStatusLabel } from './format';
import type {
  EventStatus,
  RegistrationView,
  SpeakerSubmissionView,
} from '../types/api';

/**
 * Pure grouping rules for "My events": one entry per event, built from the attendee
 * registrations and the speaker submissions of the signed-in member.
 *
 * Only the applicant-visible status the API returns is used. `review_note` is never read here.
 */

export type AttendeeKind =
  | 'pending'
  | 'registered'
  | 'not_selected'
  | 'revoked'
  | 'canceled'
  | 'expired'
  | 'event_canceled';

export interface MyEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
}

export interface AttendeeEntry {
  kind: AttendeeKind;
  /** Chip text, for example "Pending review". */
  label: string;
  registration: RegistrationView;
}

export interface SpeakerEntry {
  kind: 'speaker';
  /** Applicant-visible submission status. */
  status: string;
  /** Chip text, for example "Speaker: Approved". */
  label: string;
  submission: SpeakerSubmissionView;
}

export interface MyEvent {
  eventId: string;
  event: MyEventSummary;
  attendee: AttendeeEntry | null;
  speaker: SpeakerEntry | null;
  /** The attendee row was replaced by an approved speaker proposal (folded into the speaker chip). */
  convertedToSpeaker: boolean;
}

export interface MyEventsSplit {
  upcoming: MyEvent[];
  past: MyEvent[];
}

const ATTENDEE_LABELS: Record<AttendeeKind, string> = {
  pending: 'Pending review',
  registered: 'Registered',
  not_selected: 'Not selected',
  revoked: 'Revoked',
  canceled: 'Canceled',
  expired: 'Application expired',
  event_canceled: 'Event canceled',
};

const ATTENDEE_DESCRIPTIONS: Record<AttendeeKind, string> = {
  pending: 'Your application is waiting for an organizer decision. It does not reserve a seat or provide a ticket.',
  registered: 'Your application was approved. Your ticket is above.',
  not_selected: 'Your application was not selected. You can apply again while registration is open.',
  revoked: 'Your registration was revoked by an organizer. You cannot apply again for this event.',
  canceled: 'This registration was canceled.',
  expired: 'The event started before your application was reviewed.',
  event_canceled: 'This event was canceled.',
};

export const ATTENDEE_TONE_KEY = {
  pending: 'pending',
  registered: 'registered',
  not_selected: 'rejected',
  revoked: 'revoked',
  canceled: 'cancelled',
  expired: 'application_expired',
  event_canceled: 'event_cancelled',
} as const;

export function attendeeDescription(kind: AttendeeKind): string {
  return ATTENDEE_DESCRIPTIONS[kind];
}

export function isConvertedRegistration(registration: RegistrationView): boolean {
  return registration.closed_reason === 'converted_to_speaker';
}

/** Shared presentation for the applicant-visible status. The event page also tracks the start on its clock. */
export function attendeeKind(
  registration: { status: string; effective_status: string },
  eventStarted = false,
): AttendeeKind {
  const effective = registration.effective_status || registration.status;
  if (effective === 'event_cancelled') return 'event_canceled';
  if (effective === 'application_expired') return 'expired';
  if (effective === 'event_completed') return registration.status === 'registered' ? 'registered' : 'expired';
  switch (effective) {
    case 'registered':
      return 'registered';
    case 'revoked':
      return 'revoked';
    case 'rejected':
      return 'not_selected';
    case 'cancelled':
      return 'canceled';
    default:
      return eventStarted ? 'expired' : 'pending';
  }
}

export function attendeeLabel(kind: AttendeeKind): string {
  return ATTENDEE_LABELS[kind];
}

const ATTENDEE_RANK: Record<AttendeeKind, number> = {
  registered: 6,
  pending: 5,
  revoked: 4,
  expired: 3,
  event_canceled: 2,
  not_selected: 1,
  canceled: 0,
};

function registrationTimestamp(registration: RegistrationView): number {
  const value =
    registration.cancelled_at ?? registration.registered_at ?? registration.applied_at ?? null;
  const ms = value ? new Date(value).getTime() : 0;
  return Number.isFinite(ms) ? ms : 0;
}

/** Most relevant attendee row of one event (a live row beats a closed one, then the newest). */
function pickRegistration(rows: RegistrationView[]): RegistrationView | null {
  let best: RegistrationView | null = null;
  for (const row of rows) {
    if (!best) {
      best = row;
      continue;
    }
    const rank = ATTENDEE_RANK[attendeeKind(row)] - ATTENDEE_RANK[attendeeKind(best)];
    if (rank > 0 || (rank === 0 && registrationTimestamp(row) > registrationTimestamp(best))) {
      best = row;
    }
  }
  return best;
}

function submissionTimestamp(submission: SpeakerSubmissionView): number {
  const ms = new Date(submission.updated_at ?? submission.submitted_at).getTime();
  return Number.isFinite(ms) ? ms : 0;
}

function pickSubmission(rows: SpeakerSubmissionView[]): SpeakerSubmissionView | null {
  let best: SpeakerSubmissionView | null = null;
  for (const row of rows) {
    const active = (s: SpeakerSubmissionView) => !['withdrawn', 'rejected', 'revoked'].includes(s.effective_status || s.status);
    if (
      !best ||
      (active(row) && !active(best)) ||
      (active(row) === active(best) && submissionTimestamp(row) > submissionTimestamp(best))
    ) {
      best = row;
    }
  }
  return best;
}

function speakerEntry(submission: SpeakerSubmissionView, converted: boolean): SpeakerEntry {
  const status = submission.effective_status || submission.status;
  const base = `Speaker: ${submissionStatusLabel(status)}`;
  const label =
    converted && status === 'approved' ? `${base} - replaces attendee registration` : base;
  return { kind: 'speaker', status, label, submission };
}

/** End of an event as a timestamp; falls back to the start when the end is missing. */
export function eventEndMs(event: { starts_at: string; ends_at?: string | null }): number {
  const ms = new Date(event.ends_at ?? event.starts_at).getTime();
  return Number.isFinite(ms) ? ms : 0;
}

function eventStartMs(event: { starts_at: string }): number {
  const ms = new Date(event.starts_at).getTime();
  return Number.isFinite(ms) ? ms : 0;
}

/** One entry per event. Converted attendee rows are folded into the speaker chip. */
export function buildMyEvents(
  registrations: RegistrationView[],
  submissions: SpeakerSubmissionView[],
): MyEvent[] {
  const byEvent = new Map<
    string,
    { event: MyEventSummary; regs: RegistrationView[]; converted: boolean; subs: SpeakerSubmissionView[] }
  >();
  const slot = (event: MyEventSummary) => {
    let existing = byEvent.get(event.id);
    if (!existing) {
      existing = { event, regs: [], converted: false, subs: [] };
      byEvent.set(event.id, existing);
    }
    return existing;
  };

  for (const registration of registrations) {
    const group = slot(registration.event);
    if (isConvertedRegistration(registration)) group.converted = true;
    else group.regs.push(registration);
  }
  for (const submission of submissions) {
    const event = submission.event;
    const group = slot({
      id: event.id,
      title: event.title,
      status: event.status,
      starts_at: event.starts_at,
      ends_at: event.ends_at ?? event.starts_at,
    });
    group.subs.push(submission);
  }

  const entries: MyEvent[] = [];
  for (const { event, regs, converted, subs } of byEvent.values()) {
    const registration = pickRegistration(regs);
    const submission = pickSubmission(subs);
    const kind = registration ? attendeeKind(registration) : null;
    entries.push({
      eventId: event.id,
      event,
      attendee: registration && kind ? { kind, label: attendeeLabel(kind), registration } : null,
      speaker: submission ? speakerEntry(submission, converted) : null,
      convertedToSpeaker: converted,
    });
  }
  return entries;
}

export function isPastEvent(entry: MyEvent, nowMs: number): boolean {
  return eventEndMs(entry.event) <= nowMs;
}

/** Upcoming: soonest first. Past: most recent first. The split is by the end of the event. */
export function splitMyEvents(entries: MyEvent[], nowMs: number = Date.now()): MyEventsSplit {
  const upcoming = entries
    .filter((entry) => !isPastEvent(entry, nowMs))
    .sort((a, b) => eventStartMs(a.event) - eventStartMs(b.event) || a.event.title.localeCompare(b.event.title));
  const past = entries
    .filter((entry) => isPastEvent(entry, nowMs))
    .sort((a, b) => eventStartMs(b.event) - eventStartMs(a.event) || a.event.title.localeCompare(b.event.title));
  return { upcoming, past };
}

/** The member has an approved place with a QR ticket: a registered attendee or an approved speaker. */
export function hasApprovedTicket(entry: MyEvent): boolean {
  return entry.attendee?.kind === 'registered' || entry.speaker?.status === 'approved';
}

/**
 * Event that takes place today (calendar day in Vietnam time, `Asia/Ho_Chi_Minh`) and has not ended,
 * for which the member holds an approved ticket.
 */
export function isTodayTicketEvent(entry: MyEvent, nowMs: number): boolean {
  if (!hasApprovedTicket(entry) || isPastEvent(entry, nowMs)) return false;
  const today = eventDateKey(new Date(nowMs).toISOString());
  const startDay = eventDateKey(entry.event.starts_at);
  const endDay = eventDateKey(entry.event.ends_at ?? entry.event.starts_at);
  return startDay <= today && today <= endDay;
}

/** Upcoming list with today's ticket events pinned first; the order inside both groups is kept. */
export function pinTodayEvents(upcoming: MyEvent[], nowMs: number): { today: MyEvent[]; later: MyEvent[] } {
  const today: MyEvent[] = [];
  const later: MyEvent[] = [];
  for (const entry of upcoming) (isTodayTicketEvent(entry, nowMs) ? today : later).push(entry);
  return { today, later };
}

export function findMyEvent(entries: MyEvent[], eventId: string): MyEvent | null {
  return entries.find((entry) => entry.eventId === eventId) ?? null;
}
