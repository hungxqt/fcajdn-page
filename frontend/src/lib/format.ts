import type {
  ApproveBlockedReason,
  EventStatus,
  LocationType,
  LocationView,
  RegistrationStatus,
  SubmissionStatus,
} from '../types/api';

/**
 * The single zone every read-only view renders in (design 8.11.1, 8.17). It is also the default
 * event timezone in the Admin editor. Event `timezone` values stay in the API, the editor and
 * backend-rendered emails; read-only views never show an IANA identifier, so they must not mix zones.
 */
export const DEFAULT_DISPLAY_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const displayParts = new Intl.DateTimeFormat('vi-VN', {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});

// Composed from parts so the order and separators do not depend on the runtime's ICU data.
function displayDayAndTime(date: Date): { day: string; time: string } {
  const p = Object.fromEntries(displayParts.formatToParts(date).map(({ type, value }) => [type, value]));
  return { day: `${p.day}/${p.month}/${p.year}`, time: `${p.hour}:${p.minute}` };
}

function parseInstant(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

/** `20/12/2026, 09:00` in Vietnam time; `—` when missing or unparseable. */
export function formatEventDateTime(iso: string | null | undefined): string {
  const date = parseInstant(iso);
  if (!date) return '—';
  const { day, time } = displayDayAndTime(date);
  return `${day}, ${time}`;
}

/** Same day: `20/12/2026, 09:00 – 11:00`; otherwise both ends in full. Days compare after conversion. */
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

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

// Editor conversion is strict: invalid zones must never silently shift submitted instants.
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
      offsets.add(Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute, +p.second) -
        (probe.getTime() - probe.getUTCMilliseconds()));
    }
    const candidates = [...offsets].map((offset) => new Date(wall - offset).toISOString())
      .filter(sameWallTime);
    // A gap has no candidate; an overlap needs an explicit offset (not offered by this editor).
    return candidates.length === 1 ? candidates[0] : null;
  } catch {
    return null;
  }
}

export function formatLocationLabel(loc: LocationView): string {
  if (loc.type === 'online') {
    return 'Trực tuyến';
  }
  if (loc.type === 'hybrid') {
    return loc.venue_name ? `Kết hợp · ${loc.venue_name}` : 'Kết hợp (Trực tiếp & Trực tuyến)';
  }
  if (loc.venue_name && loc.venue_address) {
    return `${loc.venue_name} — ${loc.venue_address}`;
  }
  return loc.venue_name || loc.venue_address || 'Trực tiếp';
}

export function locationTypeLabel(type: LocationType): string {
  switch (type) {
    case 'in_person':
      return 'Trực tiếp';
    case 'online':
      return 'Trực tuyến';
    case 'hybrid':
      return 'Kết hợp';
  }
}

export function eventStatusLabel(status: EventStatus | string): string {
  switch (status) {
    case 'draft':
      return 'Bản nháp';
    case 'published':
      return 'Đang mở';
    case 'cancelled':
      return 'Đã hủy';
    case 'completed':
      return 'Đã kết thúc';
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
  if ((status === 'pending' || status === 'approved') && (eventStatus === 'cancelled' || eventStatus === 'completed')) {
    return `event_${eventStatus}`;
  }
  return status;
}

export function submissionStatusLabel(effectiveStatus: string): string {
  switch (effectiveStatus) {
    case 'pending':
      return 'Chờ duyệt';
    case 'approved':
      return 'Đã duyệt';
    case 'rejected':
      return 'Bị từ chối';
    case 'withdrawn':
      return 'Đã rút';
    case 'event_cancelled':
      return 'Sự kiện đã hủy';
    case 'event_completed':
      return 'Sự kiện đã kết thúc';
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
): string {
  switch (effectiveStatus) {
    case 'waitlisted':
      return 'Danh sách chờ';
    case 'waitlist_expired':
      return 'Danh sách chờ đã hết hạn';
    case 'pending':
      return 'Đang chờ duyệt';
    case 'registered':
      return 'Đã được duyệt tham dự';
    case 'rejected':
      return 'Đơn tham dự bị từ chối';
    case 'cancelled':
      return 'Đã hủy';
    case 'application_expired':
      return 'Đơn hết hạn xử lý';
    case 'event_cancelled':
      return 'Sự kiện đã hủy';
    case 'event_completed':
      return 'Sự kiện đã kết thúc';
    default:
      return rawStatus === 'cancelled' ? 'Đã hủy' : effectiveStatus;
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
export function speakerApplicationStatusLabel(status: string): string {
  switch (status) {
    case 'pending':
      return 'Đơn trình bày đang chờ duyệt';
    case 'approved':
      return 'Đã được duyệt trình bày';
    case 'rejected':
      return 'Đơn trình bày bị từ chối';
    default:
      return submissionStatusLabel(status);
  }
}

/**
 * Label of an attendee fallback (D16). `participationStatus` is the status of the attendee row the
 * fallback created, when activated.
 */
export function fallbackStatusLabel(
  effectiveStatus: string | null,
  participationStatus?: string | null,
): string {
  switch (effectiveStatus) {
    case 'requested':
      return 'Đã đăng ký dự phòng tham dự';
    case 'activated':
      switch (participationStatus) {
        case 'waitlisted':
          return 'Đang trong danh sách chờ';
        case 'pending':
          return 'Đơn tham dự dự phòng đang chờ duyệt';
        case 'registered':
          return 'Đã được duyệt tham dự';
        case 'rejected':
          return 'Đơn tham dự bị từ chối';
        case 'cancelled':
          return 'Đã hủy';
        default:
          return 'Đã tạo đơn tham dự dự phòng';
      }
    case 'unavailable':
      return 'Không thể đăng ký tham dự';
    case 'cancelled':
      return 'Đã hủy dự phòng';
    case 'superseded_approved':
      return 'Không cần dự phòng (đã được duyệt trình bày)';
    default:
      return 'Chưa đăng ký dự phòng';
  }
}

/** Human reason of an unavailable / cancelled fallback outcome. */
export function fallbackOutcomeLabel(outcome: string | null): string | null {
  switch (outcome) {
    case 'event_started':
      return 'Sự kiện đã bắt đầu trước khi đơn trình bày được xử lý.';
    case 'event_cancelled':
      return 'Sự kiện đã bị hủy.';
    case 'event_completed':
      return 'Sự kiện đã kết thúc.';
    case 'applicant_not_active':
      return 'Tài khoản của bạn đang bị tạm khóa tại thời điểm xử lý.';
    case 'application_limit_reached':
      return 'Bạn đã đạt giới hạn số lần nộp đơn tham dự cho sự kiện này.';
    case 'active_conflict':
      return 'Bạn đang có một hình thức tham gia khác cho sự kiện này.';
    case 'user_unchecked':
      return 'Bạn đã bỏ chọn đăng ký dự phòng.';
    case 'speaker_withdrawn':
      return 'Bạn đã rút đơn trình bày nên dự phòng không được kích hoạt.';
    case 'created_waitlisted':
      return 'Sự kiện đã đủ chỗ nên bạn được đưa vào danh sách chờ.';
    case 'created_pending':
      return 'Đơn tham dự dự phòng đã được tạo và đang chờ Admin xét duyệt.';
    default:
      return null;
  }
}

/** Shared notices (D16, D17). */
export const WAITLIST_NOTICE =
  'Danh sách chờ không đảm bảo bạn được tham dự. Khi có chỗ trống, đơn của bạn được chuyển sang chờ Admin xét duyệt — đó chưa phải là phê duyệt. Chỉ khi Admin duyệt, suất tham dự mới được xác nhận.';
export const PROMOTION_NOTICE =
  'Đơn được chuyển từ danh sách chờ sang chờ duyệt không có nghĩa là đã được duyệt và không giữ chỗ. Suất tham dự chỉ được xác nhận khi Admin phê duyệt.';

export function approveBlockedReasonLabel(reason: ApproveBlockedReason): string | null {
  switch (reason) {
    case 'own_application':
      return 'Bạn không thể tự duyệt đơn của chính mình.';
    case 'event_full':
      return 'Sự kiện đã đủ sức chứa tối đa.';
    case 'event_not_open':
      return 'Sự kiện không còn ở trạng thái đang mở.';
    case 'started':
      return 'Sự kiện đã bắt đầu nên không thể phê duyệt.';
    case 'applicant_not_active':
      return 'Tài khoản người nộp đang bị tạm khóa.';
    case 'not_pending':
      return 'Đơn không còn ở trạng thái chờ duyệt.';
    default:
      return null;
  }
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
    case 'event_cancelled':
      return 'destructive';
    case 'withdrawn':
    case 'event_completed':
      return 'outline';
    default:
      return 'neutral';
  }
}
