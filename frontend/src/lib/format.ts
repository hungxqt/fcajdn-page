import { replaceControlCharsWithSpace } from './search';
import type {
  ApproveBlockedReason,
  CapacitySource,
  EmailNotificationType,
  EventStatus,
  ExtraSlotStatus,
  LifecycleFilter,
  LocationType,
  LocationView,
  PromotionMode,
  QueueCategory,
  RegistrationStatus,
  SubmissionStatus,
} from '../types/api';

/** The single time zone used by every read-only view. */
export const DEFAULT_DISPLAY_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const displayParts = new Intl.DateTimeFormat('en-US', {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', hourCycle: 'h12',
});

// Composed from parts so the order and separators do not depend on runtime ICU data.
function displayDayAndTime(date: Date): { day: string; time: string } {
  const p = Object.fromEntries(displayParts.formatToParts(date).map(({ type, value }) => [type, value]));
  return { day: `${p.month}/${p.day}/${p.year}`, time: `${p.hour}:${p.minute} ${p.dayPeriod}` };
}

function parseInstant(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

/** `12/20/2026, 09:00 AM` in Ho Chi Minh City time; `—` when invalid. */
export function formatEventDateTime(iso: string | null | undefined): string {
  const date = parseInstant(iso);
  if (!date) return '—';
  const { day, time } = displayDayAndTime(date);
  return `${day}, ${time}`;
}

/** Formats a compact date and time range in Ho Chi Minh City time. */
export function formatDateRange(startsAt: string, endsAt: string): string {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end) return '—';
  const s = displayDayAndTime(start);
  const e = displayDayAndTime(end);
  return s.day === e.day
    ? `${s.day}, ${s.time} – ${e.time}`
    : `${s.day}, ${s.time} – ${e.day}, ${e.time}`;
}

/** Returns `MM/DD/YYYY` in `Asia/Ho_Chi_Minh`, or `null` when invalid. */
export function displayDayInVietnamTime(iso: string | null | undefined): string | null {
  const date = parseInstant(iso);
  return date ? displayDayAndTime(date).day : null;
}

export function formatCheckInMethodLabel(method: string | null | undefined): string | null {
  if (!method) return null;
  if (method === 'qr') return 'QR';
  if (method === 'manual') return 'Manual';
  return method;
}

/** Formats a roster check-in cell in `Asia/Ho_Chi_Minh`. */
export function formatCheckInRosterStatus(
  checkedInAt: string | null | undefined,
  method?: string | null,
): string {
  const date = parseInstant(checkedInAt);
  if (!date) return 'Not checked in';
  const { day, time } = displayDayAndTime(date);
  const shortDayMonth = day.slice(0, 5);
  const methodLabel = formatCheckInMethodLabel(method);
  return methodLabel
    ? `Checked in (${time} ${shortDayMonth} · ${methodLabel})`
    : `Checked in (${time} ${shortDayMonth})`;
}

/** Formats an agenda session slot in `Asia/Ho_Chi_Minh`. */
export function formatSessionTimeSlot(
  startsAt: string | null | undefined,
  endsAt: string | null | undefined,
  showDate = false,
): string | null {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end) return null;
  const s = displayDayAndTime(start);
  const e = displayDayAndTime(end);
  if (s.day !== e.day) {
    return `${s.day}, ${s.time} – ${e.day}, ${e.time}`;
  }
  return showDate ? `${s.day}, ${s.time} – ${e.time}` : `${s.time} – ${e.time}`;
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function zonedParts(date: Date, timeZone: string): Record<string, string> {
  return Object.fromEntries(new Intl.DateTimeFormat('en-CA', {
    timeZone, year: 'numeric', month: '2-digit', day: '2-digit',
    hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23',
  }).formatToParts(date).map(({ type, value }) => [type, value]));
}

export function toDatetimeLocalValue(
  iso: string | null | undefined, timeZone = DEFAULT_DISPLAY_TIME_ZONE,
): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  try {
    const p = zonedParts(date, timeZone);
    const milliseconds = date.getUTCMilliseconds();
    const seconds = p.second !== '00' || milliseconds ? `:${p.second}` : '';
    const fraction = milliseconds ? `.${String(milliseconds).padStart(3, '0')}` : '';
    return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}${seconds}${fraction}`;
  } catch {
    return '';
  }
}

export function toIsoUtcOrNull(
  localValue: string, timeZone = DEFAULT_DISPLAY_TIME_ZONE, originalIso?: string | null,
): string | null {
  const value = localValue.trim();
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?$/.exec(value);
  if (!match) return null;
  const [, y, mo, d, h, mi, sec = '0', ms = '0'] = match;
  const wall = Date.UTC(+y, +mo - 1, +d, +h, +mi, +sec, +ms.padEnd(3, '0'));
  const date = new Date(wall);
  if (date.getUTCFullYear() !== +y || date.getUTCMonth() !== +mo - 1 ||
      date.getUTCDate() !== +d || +h > 23 || +mi > 59 || +sec > 59) return null;
  const sameWallTime = (iso: string) => {
    const rendered = toDatetimeLocalValue(iso, timeZone);
    return rendered && new Date(`${rendered}Z`).getTime() === wall;
  };
  if (originalIso && sameWallTime(originalIso)) return originalIso;
  try {
    const offsets = new Set<number>();
    for (let hours = -36; hours <= 36; hours += 6) {
      const probe = new Date(wall + hours * 3_600_000);
      const p = zonedParts(probe, timeZone);
      offsets.add(Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute, +p.second) -
        (probe.getTime() - probe.getUTCMilliseconds()));
    }
    const candidates = [...offsets].map((offset) => new Date(wall - offset).toISOString())
      .filter(sameWallTime);
    return candidates.length === 1 ? candidates[0] : null;
  } catch {
    return null;
  }
}

export function formatLocationLabel(loc: LocationView): string {
  if (loc.type === 'online') return 'Online';
  if (loc.type === 'hybrid') {
    return loc.venue_name ? `Hybrid · ${loc.venue_name}` : 'Hybrid (in person and online)';
  }
  if (loc.venue_name && loc.venue_address) return `${loc.venue_name} — ${loc.venue_address}`;
  return loc.venue_name || loc.venue_address || 'In person';
}

export function locationTypeLabel(type: LocationType): string {
  switch (type) {
    case 'in_person': return 'In person';
    case 'online': return 'Online';
    case 'hybrid': return 'Hybrid';
  }
}

export function eventStatusLabel(status: EventStatus | string): string {
  switch (status) {
    case 'draft': return 'Draft';
    case 'published': return 'Published';
    case 'cancelled': return 'Canceled';
    case 'completed': return 'Completed';
    default: return status;
  }
}

export function computeEffectiveSubmissionStatus(
  status: SubmissionStatus,
  eventStatus: EventStatus,
  provided?: string,
): string {
  if (provided) return provided;
  if ((status === 'pending' || status === 'revision_requested' || status === 'approved') &&
      (eventStatus === 'cancelled' || eventStatus === 'completed')) {
    return `event_${eventStatus}`;
  }
  return status;
}

export function submissionStatusLabel(effectiveStatus: string): string {
  switch (effectiveStatus) {
    case 'pending': return 'Pending review';
    case 'revision_requested': return 'Changes requested';
    case 'approved': return 'Approved';
    case 'rejected': return 'Rejected';
    case 'withdrawn': return 'Withdrawn';
    case 'revoked': return 'Revoked';
    case 'event_cancelled': return 'Event canceled';
    case 'event_completed': return 'Event completed';
    default: return effectiveStatus;
  }
}

export function computeEffectiveRegistrationStatus(
  status: RegistrationStatus | string,
  eventStatus: EventStatus | string,
  startsAt?: string | null,
  provided?: string,
  nowMs = Date.now(),
): string {
  if (provided) return provided;
  if ((status === 'pending' || status === 'registered' || status === 'waitlisted') &&
      (eventStatus === 'cancelled' || eventStatus === 'completed')) {
    return `event_${eventStatus}`;
  }
  if ((status === 'pending' || status === 'waitlisted') && eventStatus === 'published' && startsAt) {
    const startMs = new Date(startsAt).getTime();
    if (!Number.isNaN(startMs) && startMs <= nowMs) {
      return status === 'waitlisted' ? 'waitlist_expired' : 'application_expired';
    }
  }
  return status;
}

export function registrationStatusLabel(effectiveStatus: string, rawStatus?: RegistrationStatus): string {
  switch (effectiveStatus) {
    case 'waitlisted': return 'Waitlisted';
    case 'waitlist_expired': return 'Waitlist expired';
    case 'pending': return 'Pending review';
    case 'registered': return 'Approved';
    case 'rejected': return 'Rejected';
    case 'cancelled': return 'Canceled';
    case 'application_expired': return 'Application expired';
    case 'event_cancelled': return 'Event canceled';
    case 'event_completed': return 'Event completed';
    default: return rawStatus === 'cancelled' ? 'Canceled' : effectiveStatus;
  }
}

export type StatusBadgeTone = 'neutral' | 'ink' | 'outline' | 'destructive';

export function registrationStatusBadgeTone(effectiveStatus: string): StatusBadgeTone {
  switch (effectiveStatus) {
    case 'registered': return 'ink';
    case 'rejected':
    case 'event_cancelled': return 'destructive';
    case 'cancelled':
    case 'event_completed':
    case 'application_expired':
    case 'waitlist_expired': return 'outline';
    default: return 'neutral';
  }
}

export function speakerApplicationStatusLabel(status: string): string {
  switch (status) {
    case 'pending': return 'Proposal pending review';
    case 'revision_requested': return 'Proposal changes requested';
    case 'approved': return 'Talk approved';
    case 'rejected': return 'Proposal rejected';
    case 'revoked': return 'Talk revoked';
    default: return submissionStatusLabel(status);
  }
}

export function fallbackStatusLabel(
  effectiveStatus: string | null,
  participationStatus?: string | null,
): string {
  switch (effectiveStatus) {
    case 'requested': return 'Fallback requested';
    case 'activated':
      switch (participationStatus) {
        case 'waitlisted': return 'Waitlisted';
        case 'pending': return 'Fallback pending review';
        case 'registered': return 'Approved';
        case 'rejected': return 'Rejected';
        case 'cancelled': return 'Canceled';
        default: return 'Fallback registration created';
      }
    case 'unavailable': return 'Registration unavailable';
    case 'cancelled': return 'Fallback canceled';
    case 'superseded_approved': return 'Fallback not needed (talk approved)';
    default: return 'No fallback requested';
  }
}

export function fallbackOutcomeLabel(outcome: string | null): string | null {
  switch (outcome) {
    case 'event_started': return 'The event started before the proposal was reviewed.';
    case 'event_cancelled': return 'The event was canceled.';
    case 'event_completed': return 'The event has ended.';
    case 'applicant_not_active': return 'Your account was suspended when the application was reviewed.';
    case 'application_limit_reached': return 'You reached the registration application limit for this event.';
    case 'active_conflict': return 'You already have another participation role for this event.';
    case 'user_unchecked': return 'You opted out of attendee fallback.';
    case 'speaker_withdrawn': return 'The fallback was not activated because you withdrew your talk.';
    case 'created_waitlisted': return 'The event is full, so you were added to the waitlist.';
    case 'created_pending': return 'A fallback registration was created and is pending admin review.';
    default: return null;
  }
}

export const WAITLIST_NOTICE =
  'Joining the waitlist does not guarantee attendance. When space opens, your application moves to admin review. Your place is confirmed only after approval.';
export const PROMOTION_NOTICE =
  'Moving from the waitlist to review does not mean approval and does not reserve a place. Your place is confirmed only after admin approval.';
export const EXTRA_SLOT_PENDING_NOTICE =
  'An extra review slot has been assigned to this application. Attendance is not confirmed and no ticket is issued until an admin approves it.';

export function approveBlockedReasonLabel(reason: ApproveBlockedReason): string | null {
  switch (reason) {
    case 'own_application': return 'You cannot approve your own application.';
    case 'event_full': return 'The event has reached maximum capacity.';
    case 'event_not_open': return 'The event is no longer published.';
    case 'started':
    case 'event_started': return 'The event has started, so this application cannot be approved.';
    case 'applicant_not_active': return 'The applicant account is suspended.';
    case 'not_pending': return 'The application is no longer pending review.';
    case 'priority_ahead': return 'An eligible earlier applicant is still pending review for general capacity.';
    default: return null;
  }
}

export function extraSlotStatusLabel(status: ExtraSlotStatus | string): string {
  switch (status) {
    case 'allocated': return 'Open for review';
    case 'consumed': return 'Confirmed (used)';
    case 'revoked': return 'Revoked';
    case 'released_withdrawn': return 'Released (applicant withdrew)';
    case 'released_rejected': return 'Released (application rejected)';
    case 'released_cancelled': return 'Released (registration canceled)';
    case 'voided_event_cancelled': return 'Voided (event canceled)';
    case 'expired': return 'Expired unused';
    default: return status;
  }
}

export function extraSlotStatusBadgeTone(status: ExtraSlotStatus | string): StatusBadgeTone {
  switch (status) {
    case 'consumed': return 'ink';
    case 'allocated': return 'neutral';
    case 'revoked':
    case 'voided_event_cancelled':
    case 'released_rejected': return 'destructive';
    case 'expired':
    case 'released_withdrawn':
    case 'released_cancelled': return 'outline';
    default: return 'neutral';
  }
}

export function queueCategoryLabel(category: QueueCategory | string | undefined): string {
  switch (category) {
    case 'targeted_extra': return 'Targeted extra slot';
    case 'promoted_waitlist': return 'Promoted from waitlist';
    case 'direct_pending': return 'Direct application';
    default: return 'Direct application';
  }
}

export function promotionModeLabel(mode: PromotionMode | string | null | undefined): string | null {
  switch (mode) {
    case 'auto_fifo': return 'Automatic FIFO';
    case 'admin_fifo': return 'Admin FIFO promotion';
    case 'admin_override': return 'Admin priority override';
    case 'admin_batch': return 'Admin batch FIFO promotion';
    case 'targeted_extra': return 'Targeted extra slot';
    default: return null;
  }
}

export function capacitySourceLabel(source: CapacitySource | string | null | undefined): string | null {
  switch (source) {
    case 'targeted_extra': return 'Targeted extra slot';
    case 'general': return 'General capacity';
    default: return null;
  }
}

export function lifecycleFilterLabel(filter: LifecycleFilter): string {
  switch (filter) {
    case 'active': return 'Active';
    case 'expired': return 'Expired / Closed';
    case 'all':
    default: return 'All time';
  }
}

export function capacityAuditSourceLabel(source: string): string {
  switch (source) {
    case 'capacity_patch': return 'Capacity adjustment';
    case 'event_update': return 'Event update';
    default: return source;
  }
}

/** Formats a pending or wait duration. */
export function formatPendingAge(seconds: number | null | undefined): string | null {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) return null;
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 1) return 'Just now';
  if (totalMinutes < 60) return `${totalMinutes} min`;
  const totalHours = Math.floor(totalMinutes / 60);
  if (totalHours < 48) return `${totalHours} hr`;
  const days = Math.floor(totalHours / 24);
  const remHours = totalHours % 24;
  return remHours > 0 ? `${days} days ${remHours} hr` : `${days} days`;
}

export function eventStatusBadgeTone(status: string): StatusBadgeTone {
  switch (status) {
    case 'published': return 'ink';
    case 'cancelled': return 'destructive';
    case 'completed': return 'outline';
    default: return 'neutral';
  }
}

export function submissionStatusBadgeTone(effectiveStatus: string): StatusBadgeTone {
  switch (effectiveStatus) {
    case 'approved': return 'ink';
    case 'rejected':
    case 'revoked':
    case 'event_cancelled': return 'destructive';
    case 'withdrawn':
    case 'event_completed': return 'outline';
    default: return 'neutral';
  }
}

export const EMAIL_NOTIFICATION_TYPES: readonly EmailNotificationType[] = [
  'event_published', 'attendee_application_received', 'attendee_application_reviewed',
  'waitlist_joined', 'waitlist_promoted', 'extra_slot_allocated',
  'speaker_fallback_unavailable', 'speaker_submission_received', 'speaker_submission_reviewed',
  'speaker_submission_revoked', 'speaker_submission_revision_requested', 'event_cancelled',
  'event_schedule_changed', 'event_reminder_24h', 'admin_stalled_pending_alert',
  'event_announcement',
];

export function emailNotificationTypeLabel(type: EmailNotificationType | string): string {
  switch (type) {
    case 'event_published': return 'New event published';
    case 'attendee_application_received': return 'Registration application received';
    case 'attendee_application_reviewed': return 'Registration decision';
    case 'waitlist_joined': return 'Added to waitlist';
    case 'waitlist_promoted': return 'Moved from waitlist to review';
    case 'extra_slot_allocated': return 'Extra review slot assigned';
    case 'speaker_fallback_unavailable': return 'Attendee fallback unavailable';
    case 'speaker_submission_received': return 'Speaker proposal received';
    case 'speaker_submission_reviewed': return 'Speaker proposal decision';
    case 'speaker_submission_revoked': return 'Talk revoked';
    case 'speaker_submission_revision_requested': return 'Proposal changes requested';
    case 'event_cancelled': return 'Event canceled';
    case 'event_schedule_changed': return 'Event schedule or location updated';
    case 'event_reminder_24h': return 'Event reminder (24 hr)';
    case 'admin_stalled_pending_alert': return 'Overdue applications alert (admin)';
    case 'event_announcement': return 'Organizer announcement';
    default: return type;
  }
}

export function announcementAudienceLabel(
  audience: 'all_confirmed' | 'confirmed_attendees' | 'approved_speakers' | string,
): string {
  switch (audience) {
    case 'all_confirmed':
      return 'All confirmed attendees and approved speakers';
    case 'confirmed_attendees':
      return 'Confirmed attendees only';
    case 'approved_speakers':
      return 'Approved speakers only';
    default:
      return audience;
  }
}

const CLONE_TITLE_SUFFIX = ' (Copy)';
const CLONE_TITLE_MAX_CHARS = 200;

export function buildDefaultCloneTitle(sourceTitle: string): string {
  const cleaned = replaceControlCharsWithSpace(sourceTitle).replace(/\s+/g, ' ').trim();
  const suffixChars = Array.from(CLONE_TITLE_SUFFIX).length;
  const maxBaseChars = CLONE_TITLE_MAX_CHARS - suffixChars;
  let codePoints = Array.from(cleaned).slice(0, maxBaseChars);
  while (codePoints.length > 0 && codePoints.join('').length + CLONE_TITLE_SUFFIX.length > CLONE_TITLE_MAX_CHARS) {
    codePoints = codePoints.slice(0, -1);
  }
  const base = codePoints.join('').trimEnd();
  return base.length === 0 ? 'Event copy' : `${base}${CLONE_TITLE_SUFFIX}`;
}

export function suggestClonedStartsAt(
  sourceStartsAt: string,
  timeZone = DEFAULT_DISPLAY_TIME_ZONE,
  nowMs = Date.now(),
): string {
  const sourceDate = parseInstant(sourceStartsAt);
  if (!sourceDate) return '';
  const sourceMs = sourceDate.getTime();
  const weekMs = 7 * 86_400_000;
  const k = Math.max(1, Math.ceil((nowMs + 3_600_000 - sourceMs) / weekMs));
  const shiftedInstant = new Date(sourceMs + k * weekMs);
  const shiftedIso = shiftedInstant.toISOString();
  const sourceLocal = toDatetimeLocalValue(sourceStartsAt, timeZone);
  const shiftedLocal = toDatetimeLocalValue(shiftedIso, timeZone);
  if (!sourceLocal || !shiftedLocal) return shiftedLocal;
  const timePart = sourceLocal.slice(10);
  const datePart = shiftedLocal.slice(0, 10);
  const candidate = `${datePart}${timePart}`;
  const candidateIso = toIsoUtcOrNull(candidate, timeZone);
  if (candidateIso && new Date(candidateIso).getTime() > nowMs) return candidate;
  return shiftedLocal;
}

/** Formats an event duration. */
export function formatDurationLabel(startsAt: string, endsAt: string): string {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end || end.getTime() <= start.getTime()) return '—';
  const totalMinutes = Math.round((end.getTime() - start.getTime()) / 60_000);
  if (totalMinutes < 60) return `${Math.max(1, totalMinutes)} min`;
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (minutes === 0) return `${hours} hr`;
  return `${hours} hr ${minutes} min`;
}

export function emailSkippedReasonLabel(reason: string | null | undefined): string | null {
  if (!reason) return null;
  switch (reason) {
    case 'email_ownership_unproven': return 'Email ownership not verified';
    case 'recipient_opted_out':
    case 'opted_out':
    case 'unsubscribed': return 'Recipient opted out of notifications';
    case 'user_not_active':
    case 'user_inactive':
    case 'user_suspended':
    case 'user_deactivated': return 'Recipient account is not active';
    case 'email_not_verified': return 'Email not verified';
    case 'event_not_published':
    case 'event_status_changed': return 'Event status changed';
    case 'event_already_started': return 'Event already started';
    case 'superseded_schedule_revision': return 'A newer event schedule is available';
    case 'participation_status_changed':
    case 'submission_status_changed': return 'Registration or proposal status changed';
    case 'application_status_changed': return 'Registration status changed';
    case 'fallback_status_changed': return 'Fallback status changed';
    case 'allocation_status_changed': return 'Extra slot status changed';
    case 'stalled_backlog_cleared': return 'No overdue applications remain';
    default: return reason;
  }
}

export function userStatusLabel(status: string): string {
  switch (status) {
    case 'active': return 'Active';
    case 'suspended': return 'Suspended';
    case 'deactivated': return 'Deactivated';
    default: return status;
  }
}

export function userStatusBadgeTone(status: string): StatusBadgeTone {
  switch (status) {
    case 'active': return 'ink';
    case 'suspended': return 'destructive';
    case 'deactivated': return 'outline';
    default: return 'neutral';
  }
}
