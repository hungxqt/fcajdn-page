import { getCurrentLocale, translate } from '../i18n/localeStore';
import type { Locale } from '../i18n/types';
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

/**
 * The single zone every read-only view renders in (design 8.11.1, 8.17). It is also the default
 * event timezone in the Admin editor. Event `timezone` values stay in the API, the editor and
 * backend-rendered emails; read-only views never show an IANA identifier, so they must not mix zones.
 */
export const DEFAULT_DISPLAY_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const displayPartsVi = new Intl.DateTimeFormat('vi-VN', {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});

const displayPartsEn = new Intl.DateTimeFormat('en-GB', {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});

// Composed from parts so the order and separators do not depend on the runtime's ICU data.
function displayDayAndTime(date: Date, locale: Locale = getCurrentLocale()): { day: string; time: string } {
  const formatter = locale === 'en' ? displayPartsEn : displayPartsVi;
  const p = Object.fromEntries(formatter.formatToParts(date).map(({ type, value }) => [type, value]));
  return { day: `${p.day}/${p.month}/${p.year}`, time: `${p.hour}:${p.minute}` };
}

function parseInstant(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

/** `20/12/2026, 09:00` in Vietnam time; `—` when missing or unparseable. */
export function formatEventDateTime(iso: string | null | undefined, locale: Locale = getCurrentLocale()): string {
  const date = parseInstant(iso);
  if (!date) return translate(locale, 'common.emptyDash');
  const { day, time } = displayDayAndTime(date, locale);
  return `${day}, ${time}`;
}

/** Same day: `20/12/2026, 09:00 – 11:00`; otherwise both ends in full. Days compare after conversion. */
export function formatDateRange(startsAt: string, endsAt: string, locale: Locale = getCurrentLocale()): string {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end) return translate(locale, 'common.emptyDash');
  const s = displayDayAndTime(start, locale);
  const e = displayDayAndTime(end, locale);
  return s.day === e.day
    ? `${s.day}, ${s.time} – ${e.time}`
    : `${s.day}, ${s.time} – ${e.day}, ${e.time}`;
}

/** Returns `DD/MM/YYYY` in `Asia/Ho_Chi_Minh`, or `null` when missing/invalid. */
export function displayDayInVietnamTime(iso: string | null | undefined, locale: Locale = getCurrentLocale()): string | null {
  const date = parseInstant(iso);
  return date ? displayDayAndTime(date, locale).day : null;
}

export function formatCheckInMethodLabel(
  method: string | null | undefined,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (!method) return null;
  if (method === 'qr') return translate(locale, 'format.methodQr');
  if (method === 'manual') return translate(locale, 'format.methodManual');
  return method;
}

/**
 * Formats roster check-in cell in `Asia/Ho_Chi_Minh` without raw IANA zone labels:
 * e.g. `Đã check-in (19:15 10/11 · QR)` or `Chưa check-in`.
 */
export function formatCheckInRosterStatus(
  checkedInAt: string | null | undefined,
  method?: string | null,
  locale: Locale = getCurrentLocale(),
): string {
  const date = parseInstant(checkedInAt);
  if (!date) return translate(locale, 'format.notCheckedIn');
  const { day, time } = displayDayAndTime(date, locale);
  const shortDayMonth = day.slice(0, 5);
  const methodLabel = formatCheckInMethodLabel(method, locale);
  return methodLabel
    ? translate(locale, 'format.checkedInWithMethod', {
        time,
        date: shortDayMonth,
        method: methodLabel,
      })
    : translate(locale, 'format.checkedInSimple', {
        time,
        date: shortDayMonth,
      });
}

/**
 * Formats an agenda session slot in `Asia/Ho_Chi_Minh` without IANA zone labels:
 * - Same day on single-day event (`showDate === false`): `09:00 – 09:45`
 * - Same day on multi-day event (`showDate === true`): `20/12/2026, 09:00 – 09:45`
 * - Cross-midnight slot: `20/12/2026, 23:30 – 21/12/2026, 00:15`
 */
export function formatSessionTimeSlot(
  startsAt: string | null | undefined,
  endsAt: string | null | undefined,
  showDate = false,
  locale: Locale = getCurrentLocale(),
): string | null {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end) return null;
  const s = displayDayAndTime(start, locale);
  const e = displayDayAndTime(end, locale);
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

// Editor conversion is strict: invalid zones must never silently shift submitted instants.
function zonedParts(date: Date, timeZone: string): Record<string, string> {
  return Object.fromEntries(
    new Intl.DateTimeFormat('en-CA', {
      timeZone,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hourCycle: 'h23',
    })
      .formatToParts(date)
      .map(({ type, value }) => [type, value]),
  );
}

export function toDatetimeLocalValue(
  iso: string | null | undefined,
  timeZone = DEFAULT_DISPLAY_TIME_ZONE,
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
  localValue: string,
  timeZone = DEFAULT_DISPLAY_TIME_ZONE,
  originalIso?: string | null,
): string | null {
  const value = localValue.trim();
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?$/.exec(value);
  if (!match) return null;
  const [, y, mo, d, h, mi, sec = '0', ms = '0'] = match;
  const wall = Date.UTC(+y, +mo - 1, +d, +h, +mi, +sec, +ms.padEnd(3, '0'));
  const date = new Date(wall);
  if (
    date.getUTCFullYear() !== +y ||
    date.getUTCMonth() !== +mo - 1 ||
    date.getUTCDate() !== +d ||
    +h > 23 ||
    +mi > 59 ||
    +sec > 59
  ) {
    return null;
  }
  const sameWallTime = (iso: string) => {
    const rendered = toDatetimeLocalValue(iso, timeZone);
    // Compare wall values including optional seconds, never parse them in the host timezone.
    return rendered && new Date(`${rendered}Z`).getTime() === wall;
  };
  // Preserve precision and the chosen side of a DST overlap when editing an unchanged field.
  if (originalIso && sameWallTime(originalIso)) return originalIso;
  try {
    const offsets = new Set<number>();
    // Probe both sides of possible timezone transitions, then validate each candidate by round trip.
    for (let hours = -36; hours <= 36; hours += 6) {
      const probe = new Date(wall + hours * 3_600_000);
      const p = zonedParts(probe, timeZone);
      offsets.add(
        Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute, +p.second) -
          (probe.getTime() - probe.getUTCMilliseconds()),
      );
    }
    const candidates = [...offsets]
      .map((offset) => new Date(wall - offset).toISOString())
      .filter(sameWallTime);
    // A gap has no candidate; an overlap needs an explicit offset (not offered by this editor).
    return candidates.length === 1 ? candidates[0] : null;
  } catch {
    return null;
  }
}

export function formatLocationLabel(loc: LocationView, locale: Locale = getCurrentLocale()): string {
  if (loc.type === 'online') {
    return translate(locale, 'format.online');
  }
  if (loc.type === 'hybrid') {
    return loc.venue_name
      ? translate(locale, 'format.hybridWithVenue', { venue: loc.venue_name })
      : translate(locale, 'format.hybridDefault');
  }
  if (loc.venue_name && loc.venue_address) {
    return `${loc.venue_name} — ${loc.venue_address}`;
  }
  return loc.venue_name || loc.venue_address || translate(locale, 'format.inPerson');
}

export function locationTypeLabel(type: LocationType, locale: Locale = getCurrentLocale()): string {
  switch (type) {
    case 'in_person':
      return translate(locale, 'format.locationType.in_person');
    case 'online':
      return translate(locale, 'format.locationType.online');
    case 'hybrid':
      return translate(locale, 'format.locationType.hybrid');
  }
}

export function eventStatusLabel(status: EventStatus | string, locale: Locale = getCurrentLocale()): string {
  switch (status) {
    case 'draft':
      return translate(locale, 'format.eventStatus.draft');
    case 'published':
      return translate(locale, 'format.eventStatus.published');
    case 'cancelled':
      return translate(locale, 'format.eventStatus.cancelled');
    case 'completed':
      return translate(locale, 'format.eventStatus.completed');
    default:
      return status;
  }
}

export function computeEffectiveSubmissionStatus(
  status: SubmissionStatus,
  eventStatus: EventStatus,
  provided?: string,
): string {
  if (provided) return provided;
  if (
    (status === 'pending' || status === 'revision_requested' || status === 'approved') &&
    (eventStatus === 'cancelled' || eventStatus === 'completed')
  ) {
    return `event_${eventStatus}`;
  }
  return status;
}

export function submissionStatusLabel(
  effectiveStatus: string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (effectiveStatus) {
    case 'pending':
      return translate(locale, 'format.submissionStatus.pending');
    case 'revision_requested':
      return translate(locale, 'format.submissionStatus.revision_requested');
    case 'approved':
      return translate(locale, 'format.submissionStatus.approved');
    case 'rejected':
      return translate(locale, 'format.submissionStatus.rejected');
    case 'withdrawn':
      return translate(locale, 'format.submissionStatus.withdrawn');
    case 'revoked':
      return translate(locale, 'format.submissionStatus.revoked');
    case 'event_cancelled':
      return translate(locale, 'format.submissionStatus.event_cancelled');
    case 'event_completed':
      return translate(locale, 'format.submissionStatus.event_completed');
    default:
      return effectiveStatus;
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
  if (
    (status === 'pending' || status === 'registered' || status === 'waitlisted') &&
    (eventStatus === 'cancelled' || eventStatus === 'completed')
  ) {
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

export function registrationStatusLabel(
  effectiveStatus: string,
  rawStatus?: RegistrationStatus,
  locale: Locale = getCurrentLocale(),
): string {
  switch (effectiveStatus) {
    case 'waitlisted':
      return translate(locale, 'format.registrationStatus.waitlisted');
    case 'waitlist_expired':
      return translate(locale, 'format.registrationStatus.waitlist_expired');
    case 'pending':
      return translate(locale, 'format.registrationStatus.pending');
    case 'registered':
      return translate(locale, 'format.registrationStatus.registered');
    case 'rejected':
      return translate(locale, 'format.registrationStatus.rejected');
    case 'cancelled':
      return translate(locale, 'format.registrationStatus.cancelled');
    case 'application_expired':
      return translate(locale, 'format.registrationStatus.application_expired');
    case 'event_cancelled':
      return translate(locale, 'format.registrationStatus.event_cancelled');
    case 'event_completed':
      return translate(locale, 'format.registrationStatus.event_completed');
    default:
      return rawStatus === 'cancelled'
        ? translate(locale, 'format.registrationStatus.cancelled')
        : effectiveStatus;
  }
}

export type StatusBadgeTone = 'neutral' | 'ink' | 'outline' | 'destructive';

export function registrationStatusBadgeTone(effectiveStatus: string): StatusBadgeTone {
  switch (effectiveStatus) {
    case 'registered':
      return 'ink';
    case 'rejected':
    case 'event_cancelled':
      return 'destructive';
    case 'cancelled':
    case 'event_completed':
    case 'application_expired':
    case 'waitlist_expired':
      return 'outline';
    default:
      return 'neutral';
  }
}

/** Label of the speaker submission status as shown next to a fallback (D16). */
export function speakerApplicationStatusLabel(
  status: string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (status) {
    case 'pending':
      return translate(locale, 'format.speakerAppStatus.pending');
    case 'revision_requested':
      return translate(locale, 'format.speakerAppStatus.revision_requested');
    case 'approved':
      return translate(locale, 'format.speakerAppStatus.approved');
    case 'rejected':
      return translate(locale, 'format.speakerAppStatus.rejected');
    case 'revoked':
      return translate(locale, 'format.speakerAppStatus.revoked');
    default:
      return submissionStatusLabel(status, locale);
  }
}

/**
 * Label of an attendee fallback (D16). `participationStatus` is the status of the attendee row the
 * fallback created, when activated.
 */
export function fallbackStatusLabel(
  effectiveStatus: string | null,
  participationStatus?: string | null,
  locale: Locale = getCurrentLocale(),
): string {
  switch (effectiveStatus) {
    case 'requested':
      return translate(locale, 'format.fallbackStatus.requested');
    case 'activated':
      switch (participationStatus) {
        case 'waitlisted':
          return translate(locale, 'format.fallbackStatus.activatedWaitlisted');
        case 'pending':
          return translate(locale, 'format.fallbackStatus.activatedPending');
        case 'registered':
          return translate(locale, 'format.fallbackStatus.activatedRegistered');
        case 'rejected':
          return translate(locale, 'format.fallbackStatus.activatedRejected');
        case 'cancelled':
          return translate(locale, 'format.fallbackStatus.activatedCancelled');
        default:
          return translate(locale, 'format.fallbackStatus.activatedDefault');
      }
    case 'unavailable':
      return translate(locale, 'format.fallbackStatus.unavailable');
    case 'cancelled':
      return translate(locale, 'format.fallbackStatus.cancelled');
    case 'superseded_approved':
      return translate(locale, 'format.fallbackStatus.supersededApproved');
    default:
      return translate(locale, 'format.fallbackStatus.defaultNone');
  }
}

/** Human reason of an unavailable / cancelled fallback outcome. */
export function fallbackOutcomeLabel(
  outcome: string | null,
  locale: Locale = getCurrentLocale(),
): string | null {
  switch (outcome) {
    case 'event_started':
      return translate(locale, 'format.fallbackOutcome.event_started');
    case 'event_cancelled':
      return translate(locale, 'format.fallbackOutcome.event_cancelled');
    case 'event_completed':
      return translate(locale, 'format.fallbackOutcome.event_completed');
    case 'applicant_not_active':
      return translate(locale, 'format.fallbackOutcome.applicant_not_active');
    case 'application_limit_reached':
      return translate(locale, 'format.fallbackOutcome.application_limit_reached');
    case 'active_conflict':
      return translate(locale, 'format.fallbackOutcome.active_conflict');
    case 'user_unchecked':
      return translate(locale, 'format.fallbackOutcome.user_unchecked');
    case 'speaker_withdrawn':
      return translate(locale, 'format.fallbackOutcome.speaker_withdrawn');
    case 'created_waitlisted':
      return translate(locale, 'format.fallbackOutcome.created_waitlisted');
    case 'created_pending':
      return translate(locale, 'format.fallbackOutcome.created_pending');
    default:
      return null;
  }
}

/** Shared notices (D16, D17, v1.10). Preserve default `'vi'` string constants while exposing locale-aware getters. */
export const WAITLIST_NOTICE = translate('vi', 'notices.waitlist');
export const PROMOTION_NOTICE = translate('vi', 'notices.promotion');
export const EXTRA_SLOT_PENDING_NOTICE = translate('vi', 'notices.extraSlotPending');

export function getWaitlistNotice(locale: Locale = getCurrentLocale()): string {
  return translate(locale, 'notices.waitlist');
}

export function getPromotionNotice(locale: Locale = getCurrentLocale()): string {
  return translate(locale, 'notices.promotion');
}

export function getExtraSlotPendingNotice(locale: Locale = getCurrentLocale()): string {
  return translate(locale, 'notices.extraSlotPending');
}

export function approveBlockedReasonLabel(
  reason: ApproveBlockedReason,
  locale: Locale = getCurrentLocale(),
): string | null {
  switch (reason) {
    case 'own_application':
      return translate(locale, 'format.approveBlocked.own_application');
    case 'event_full':
      return translate(locale, 'format.approveBlocked.event_full');
    case 'event_not_open':
      return translate(locale, 'format.approveBlocked.event_not_open');
    case 'started':
    case 'event_started':
      return translate(locale, 'format.approveBlocked.started');
    case 'applicant_not_active':
      return translate(locale, 'format.approveBlocked.applicant_not_active');
    case 'not_pending':
      return translate(locale, 'format.approveBlocked.not_pending');
    case 'priority_ahead':
      return translate(locale, 'format.approveBlocked.priority_ahead');
    default:
      return null;
  }
}

export function extraSlotStatusLabel(
  status: ExtraSlotStatus | string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (status) {
    case 'allocated':
      return translate(locale, 'format.extraSlotStatus.allocated');
    case 'consumed':
      return translate(locale, 'format.extraSlotStatus.consumed');
    case 'revoked':
      return translate(locale, 'format.extraSlotStatus.revoked');
    case 'released_withdrawn':
      return translate(locale, 'format.extraSlotStatus.released_withdrawn');
    case 'released_rejected':
      return translate(locale, 'format.extraSlotStatus.released_rejected');
    case 'released_cancelled':
      return translate(locale, 'format.extraSlotStatus.released_cancelled');
    case 'voided_event_cancelled':
      return translate(locale, 'format.extraSlotStatus.voided_event_cancelled');
    case 'expired':
      return translate(locale, 'format.extraSlotStatus.expired');
    default:
      return status;
  }
}

export function extraSlotStatusBadgeTone(status: ExtraSlotStatus | string): StatusBadgeTone {
  switch (status) {
    case 'consumed':
      return 'ink';
    case 'allocated':
      return 'neutral';
    case 'revoked':
    case 'voided_event_cancelled':
    case 'released_rejected':
      return 'destructive';
    case 'expired':
    case 'released_withdrawn':
    case 'released_cancelled':
      return 'outline';
    default:
      return 'neutral';
  }
}

export function queueCategoryLabel(
  category: QueueCategory | string | undefined,
  locale: Locale = getCurrentLocale(),
): string {
  switch (category) {
    case 'targeted_extra':
      return translate(locale, 'format.queueCategory.targeted_extra');
    case 'promoted_waitlist':
      return translate(locale, 'format.queueCategory.promoted_waitlist');
    case 'direct_pending':
    default:
      return translate(locale, 'format.queueCategory.direct_pending');
  }
}

export function promotionModeLabel(
  mode: PromotionMode | string | null | undefined,
  locale: Locale = getCurrentLocale(),
): string | null {
  switch (mode) {
    case 'auto_fifo':
      return translate(locale, 'format.promotionMode.auto_fifo');
    case 'admin_fifo':
      return translate(locale, 'format.promotionMode.admin_fifo');
    case 'admin_override':
      return translate(locale, 'format.promotionMode.admin_override');
    case 'admin_batch':
      return translate(locale, 'format.promotionMode.admin_batch');
    case 'targeted_extra':
      return translate(locale, 'format.promotionMode.targeted_extra');
    default:
      return null;
  }
}

export function capacitySourceLabel(
  source: CapacitySource | string | null | undefined,
  locale: Locale = getCurrentLocale(),
): string | null {
  switch (source) {
    case 'targeted_extra':
      return translate(locale, 'format.capacitySource.targeted_extra');
    case 'general':
      return translate(locale, 'format.capacitySource.general');
    default:
      return null;
  }
}

export function lifecycleFilterLabel(
  filter: LifecycleFilter,
  locale: Locale = getCurrentLocale(),
): string {
  switch (filter) {
    case 'active':
      return translate(locale, 'format.lifecycleFilter.active');
    case 'expired':
      return translate(locale, 'format.lifecycleFilter.expired');
    case 'all':
    default:
      return translate(locale, 'format.lifecycleFilter.all');
  }
}

export function capacityAuditSourceLabel(
  source: string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (source) {
    case 'capacity_patch':
      return translate(locale, 'format.capacityAuditSource.capacity_patch');
    case 'event_update':
      return translate(locale, 'format.capacityAuditSource.event_update');
    default:
      return source;
  }
}

/**
 * Formats pending/wait duration (e.g. `52 giờ` / `52 hr`, `2 ngày 4 giờ` / `2 d 4 hr`),
 * returning `null` when null/negative/non-finite (such as on started or past events).
 */
export function formatPendingAge(
  seconds: number | null | undefined,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) {
    return null;
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 1) return translate(locale, 'format.nowJust');
  if (totalMinutes < 60) {
    return translate(locale, 'format.minutesDuration', { minutes: totalMinutes });
  }
  const totalHours = Math.floor(totalMinutes / 60);
  if (totalHours < 48) {
    return translate(locale, 'format.hoursDuration', { hours: totalHours });
  }
  const days = Math.floor(totalHours / 24);
  const remHours = totalHours % 24;
  return remHours > 0
    ? translate(locale, 'format.daysHoursDuration', { days, hours: remHours })
    : translate(locale, 'format.daysDuration', { days });
}

export function eventStatusBadgeTone(status: string): StatusBadgeTone {
  switch (status) {
    case 'published':
      return 'ink';
    case 'cancelled':
      return 'destructive';
    case 'completed':
      return 'outline';
    default:
      return 'neutral';
  }
}

export function submissionStatusBadgeTone(effectiveStatus: string): StatusBadgeTone {
  switch (effectiveStatus) {
    case 'approved':
      return 'ink';
    case 'rejected':
    case 'revoked':
    case 'event_cancelled':
      return 'destructive';
    case 'withdrawn':
    case 'event_completed':
      return 'outline';
    default:
      return 'neutral';
  }
}

export const EMAIL_NOTIFICATION_TYPES: readonly EmailNotificationType[] = [
  'event_published',
  'attendee_application_received',
  'attendee_application_reviewed',
  'waitlist_joined',
  'waitlist_promoted',
  'extra_slot_allocated',
  'speaker_fallback_unavailable',
  'speaker_submission_received',
  'speaker_submission_reviewed',
  'speaker_submission_revoked',
  'speaker_submission_revision_requested',
  'event_cancelled',
  'event_schedule_changed',
  'event_reminder_24h',
  'admin_stalled_pending_alert',
  'event_announcement',
];

export function emailNotificationTypeLabel(
  type: EmailNotificationType | string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (type) {
    case 'event_published':
      return translate(locale, 'format.notificationType.event_published');
    case 'attendee_application_received':
      return translate(locale, 'format.notificationType.attendee_application_received');
    case 'attendee_application_reviewed':
      return translate(locale, 'format.notificationType.attendee_application_reviewed');
    case 'waitlist_joined':
      return translate(locale, 'format.notificationType.waitlist_joined');
    case 'waitlist_promoted':
      return translate(locale, 'format.notificationType.waitlist_promoted');
    case 'extra_slot_allocated':
      return translate(locale, 'format.notificationType.extra_slot_allocated');
    case 'speaker_fallback_unavailable':
      return translate(locale, 'format.notificationType.speaker_fallback_unavailable');
    case 'speaker_submission_received':
      return translate(locale, 'format.notificationType.speaker_submission_received');
    case 'speaker_submission_reviewed':
      return translate(locale, 'format.notificationType.speaker_submission_reviewed');
    case 'speaker_submission_revoked':
      return translate(locale, 'format.notificationType.speaker_submission_revoked');
    case 'speaker_submission_revision_requested':
      return translate(locale, 'format.notificationType.speaker_submission_revision_requested');
    case 'event_cancelled':
      return translate(locale, 'format.notificationType.event_cancelled');
    case 'event_schedule_changed':
      return translate(locale, 'format.notificationType.event_schedule_changed');
    case 'event_reminder_24h':
      return translate(locale, 'format.notificationType.event_reminder_24h');
    case 'admin_stalled_pending_alert':
      return translate(locale, 'format.notificationType.admin_stalled_pending_alert');
    case 'event_announcement':
      return translate(locale, 'format.notificationType.event_announcement');
    default:
      return type;
  }
}

export function announcementAudienceLabel(
  audience: 'all_confirmed' | 'confirmed_attendees' | 'approved_speakers' | string,
  locale: Locale = getCurrentLocale(),
): string {
  switch (audience) {
    case 'all_confirmed':
      return translate(locale, 'format.announcementAudience.all_confirmed');
    case 'confirmed_attendees':
      return translate(locale, 'format.announcementAudience.confirmed_attendees');
    case 'approved_speakers':
      return translate(locale, 'format.announcementAudience.approved_speakers');
    default:
      return audience;
  }
}

const CLONE_TITLE_MAX_CHARS = 200;

/**
 * Builds the default cloned event title (`<= 200` Unicode scalar values and UTF-16 code units),
 * matching `events::Model::default_clone_title_from` on the backend.
 */
export function buildDefaultCloneTitle(
  sourceTitle: string,
  locale: Locale = getCurrentLocale(),
): string {
  const suffix = translate(locale, 'format.cloneSuffix');
  const fallbackTitle = translate(locale, 'format.cloneFallbackTitle');
  const cleaned = replaceControlCharsWithSpace(sourceTitle).replace(/\s+/g, ' ').trim();
  const suffixChars = Array.from(suffix).length;
  const maxBaseChars = CLONE_TITLE_MAX_CHARS - suffixChars;
  let codePoints = Array.from(cleaned).slice(0, maxBaseChars);
  while (codePoints.length > 0 && codePoints.join('').length + suffix.length > CLONE_TITLE_MAX_CHARS) {
    codePoints = codePoints.slice(0, -1);
  }
  const base = codePoints.join('').trimEnd();
  return base.length === 0 ? fallbackTitle : `${base}${suffix}`;
}

/**
 * Suggests a `datetime-local` value on the same weekday at least 1 hour in the future,
 * preserving the source event's wall-clock `HH:mm(:ss)` in `timeZone`.
 */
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

  const timePart = sourceLocal.slice(10); // `THH:mm` or `THH:mm:ss`
  const datePart = shiftedLocal.slice(0, 10);
  const candidate = `${datePart}${timePart}`;
  const candidateIso = toIsoUtcOrNull(candidate, timeZone);
  if (candidateIso && new Date(candidateIso).getTime() > nowMs) {
    return candidate;
  }
  return shiftedLocal;
}

/**
 * Formats event duration (e.g. `2 giờ` / `2 hr`, `2 giờ 30 phút` / `2 hr 30 min`, `45 phút` / `45 min`).
 */
export function formatDurationLabel(
  startsAt: string,
  endsAt: string,
  locale: Locale = getCurrentLocale(),
): string {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end || end.getTime() <= start.getTime()) {
    return translate(locale, 'common.emptyDash');
  }
  const totalMinutes = Math.round((end.getTime() - start.getTime()) / 60_000);
  if (totalMinutes < 60) {
    return translate(locale, 'format.minutesDuration', {
      minutes: Math.max(1, totalMinutes),
    });
  }
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (minutes === 0) {
    return translate(locale, 'format.hoursDuration', { hours });
  }
  return translate(locale, 'format.hoursMinutesDuration', { hours, minutes });
}

export function emailSkippedReasonLabel(
  reason: string | null | undefined,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (!reason) return null;
  switch (reason) {
    case 'email_ownership_unproven':
      return translate(locale, 'format.emailSkippedReason.email_ownership_unproven');
    case 'recipient_opted_out':
    case 'opted_out':
    case 'unsubscribed':
      return translate(locale, 'format.emailSkippedReason.recipient_opted_out');
    case 'user_not_active':
    case 'user_inactive':
    case 'user_suspended':
    case 'user_deactivated':
      return translate(locale, 'format.emailSkippedReason.user_not_active');
    case 'email_not_verified':
      return translate(locale, 'format.emailSkippedReason.email_not_verified');
    case 'event_not_published':
    case 'event_status_changed':
      return translate(locale, 'format.emailSkippedReason.event_not_published');
    case 'event_already_started':
      return translate(locale, 'format.emailSkippedReason.event_already_started');
    case 'superseded_schedule_revision':
      return translate(locale, 'format.emailSkippedReason.superseded_schedule_revision');
    case 'participation_status_changed':
    case 'submission_status_changed':
      return translate(locale, 'format.emailSkippedReason.participation_status_changed');
    case 'application_status_changed':
      return translate(locale, 'format.emailSkippedReason.application_status_changed');
    case 'fallback_status_changed':
      return translate(locale, 'format.emailSkippedReason.fallback_status_changed');
    case 'allocation_status_changed':
      return translate(locale, 'format.emailSkippedReason.allocation_status_changed');
    case 'stalled_backlog_cleared':
      return translate(locale, 'format.emailSkippedReason.stalled_backlog_cleared');
    default:
      return reason;
  }
}

export function userStatusLabel(status: string, locale: Locale = getCurrentLocale()): string {
  switch (status) {
    case 'active':
      return translate(locale, 'format.userStatus.active');
    case 'suspended':
      return translate(locale, 'format.userStatus.suspended');
    case 'deactivated':
      return translate(locale, 'format.userStatus.deactivated');
    default:
      return status;
  }
}

export function userStatusBadgeTone(status: string): StatusBadgeTone {
  switch (status) {
    case 'active':
      return 'ink';
    case 'suspended':
      return 'destructive';
    case 'deactivated':
      return 'outline';
    default:
      return 'neutral';
  }
}
