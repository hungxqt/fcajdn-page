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

/** Returns `DD/MM/YYYY` in `Asia/Ho_Chi_Minh`, or `null` when missing/invalid. */
export function displayDayInVietnamTime(iso: string | null | undefined): string | null {
  const date = parseInstant(iso);
  return date ? displayDayAndTime(date).day : null;
}

export function formatCheckInMethodLabel(method: string | null | undefined): string | null {
  if (!method) return null;
  if (method === 'qr') return 'QR';
  if (method === 'manual') return 'Thủ công';
  return method;
}

/**
 * Formats roster check-in cell in `Asia/Ho_Chi_Minh` without raw IANA zone labels:
 * e.g. `Đã check-in (19:15 10/11 · QR)` or `Chưa check-in`.
 */
export function formatCheckInRosterStatus(
  checkedInAt: string | null | undefined,
  method?: string | null,
): string {
  const date = parseInstant(checkedInAt);
  if (!date) return 'Chưa check-in';
  const { day, time } = displayDayAndTime(date);
  const shortDayMonth = day.slice(0, 5);
  const methodLabel = formatCheckInMethodLabel(method);
  return methodLabel
    ? `Đã check-in (${time} ${shortDayMonth} · ${methodLabel})`
    : `Đã check-in (${time} ${shortDayMonth})`;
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
  if (
    (status === 'pending' || status === 'revision_requested' || status === 'approved') &&
    (eventStatus === 'cancelled' || eventStatus === 'completed')
  ) {
    return `event_${eventStatus}`;
  }
  return status;
}

export function submissionStatusLabel(effectiveStatus: string): string {
  switch (effectiveStatus) {
    case 'pending':
      return 'Chờ duyệt';
    case 'revision_requested':
      return 'Cần chỉnh sửa';
    case 'approved':
      return 'Đã duyệt';
    case 'rejected':
      return 'Bị từ chối';
    case 'withdrawn':
      return 'Đã rút';
    case 'revoked':
      return 'Đã thu hồi';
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
    case 'revision_requested':
      return 'Đơn trình bày cần chỉnh sửa';
    case 'approved':
      return 'Đã được duyệt trình bày';
    case 'rejected':
      return 'Đơn trình bày bị từ chối';
    case 'revoked':
      return 'Bài trình bày đã bị thu hồi';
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

/** Shared notices (D16, D17, v1.10). */
export const WAITLIST_NOTICE =
  'Danh sách chờ không đảm bảo bạn được tham dự. Khi có chỗ trống, đơn của bạn được chuyển sang chờ Admin xét duyệt — đó chưa phải là phê duyệt. Chỉ khi Admin duyệt, suất tham dự mới được xác nhận.';
export const PROMOTION_NOTICE =
  'Đơn được chuyển từ danh sách chờ sang chờ duyệt không có nghĩa là đã được duyệt và không giữ chỗ. Suất tham dự chỉ được xác nhận khi Admin phê duyệt.';
export const EXTRA_SLOT_PENDING_NOTICE =
  'Đơn được cấp suất bổ sung để Ban tổ chức xét duyệt — chưa phải xác nhận tham dự và chưa cấp vé. Suất tham dự chỉ được xác nhận sau khi Admin phê duyệt.';

export function approveBlockedReasonLabel(reason: ApproveBlockedReason): string | null {
  switch (reason) {
    case 'own_application':
      return 'Bạn không thể tự duyệt đơn của chính mình.';
    case 'event_full':
      return 'Sự kiện đã đủ sức chứa tối đa.';
    case 'event_not_open':
      return 'Sự kiện không còn ở trạng thái đang mở.';
    case 'started':
    case 'event_started':
      return 'Sự kiện đã bắt đầu nên không thể phê duyệt.';
    case 'applicant_not_active':
      return 'Tài khoản người nộp đang bị tạm khóa.';
    case 'not_pending':
      return 'Đơn không còn ở trạng thái chờ duyệt.';
    case 'priority_ahead':
      return 'Còn ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt trên sức chứa chung.';
    default:
      return null;
  }
}

export function extraSlotStatusLabel(status: ExtraSlotStatus | string): string {
  switch (status) {
    case 'allocated':
      return 'Đang mở chờ duyệt';
    case 'consumed':
      return 'Đã xác nhận (đã tiêu thụ)';
    case 'revoked':
      return 'Đã thu hồi';
    case 'released_withdrawn':
      return 'Đã giải phóng (ứng viên rút đơn)';
    case 'released_rejected':
      return 'Đã giải phóng (đơn bị từ chối)';
    case 'released_cancelled':
      return 'Đã giải phóng (hủy đăng ký)';
    case 'voided_event_cancelled':
      return 'Vô hiệu (sự kiện đã hủy)';
    case 'expired':
      return 'Hết hạn chưa sử dụng';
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

export function queueCategoryLabel(category: QueueCategory | string | undefined): string {
  switch (category) {
    case 'targeted_extra':
      return 'Suất bổ sung riêng';
    case 'promoted_waitlist':
      return 'Chuyển từ danh sách chờ';
    case 'direct_pending':
      return 'Đăng ký trực tiếp';
    default:
      return 'Đăng ký trực tiếp';
  }
}

export function promotionModeLabel(mode: PromotionMode | string | null | undefined): string | null {
  switch (mode) {
    case 'auto_fifo':
      return 'Tự động theo FIFO';
    case 'admin_fifo':
      return 'Admin chuyển theo FIFO';
    case 'admin_override':
      return 'Admin ưu tiên ngoại lệ';
    case 'admin_batch':
      return 'Admin chuyển theo lô FIFO';
    case 'targeted_extra':
      return 'Cấp suất bổ sung riêng';
    default:
      return null;
  }
}

export function capacitySourceLabel(source: CapacitySource | string | null | undefined): string | null {
  switch (source) {
    case 'targeted_extra':
      return 'Suất bổ sung riêng';
    case 'general':
      return 'Sức chứa thường';
    default:
      return null;
  }
}

export function lifecycleFilterLabel(filter: LifecycleFilter): string {
  switch (filter) {
    case 'active':
      return 'Đang mở xử lý';
    case 'expired':
      return 'Đã qua giờ / Đã đóng';
    case 'all':
    default:
      return 'Tất cả thời điểm';
  }
}

export function capacityAuditSourceLabel(source: string): string {
  switch (source) {
    case 'capacity_patch':
      return 'Điều chỉnh sức chứa';
    case 'event_update':
      return 'Chỉnh sửa sự kiện';
    default:
      return source;
  }
}

/**
 * Formats pending/wait duration in Vietnamese (e.g. `52 giờ`, `2 ngày 4 giờ`, `35 phút`),
 * returning `null` when null/negative/non-finite (such as on started or past events).
 */
export function formatPendingAge(seconds: number | null | undefined): string | null {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) {
    return null;
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 1) return 'Vừa mới';
  if (totalMinutes < 60) return `${totalMinutes} phút`;
  const totalHours = Math.floor(totalMinutes / 60);
  if (totalHours < 48) {
    return `${totalHours} giờ`;
  }
  const days = Math.floor(totalHours / 24);
  const remHours = totalHours % 24;
  return remHours > 0 ? `${days} ngày ${remHours} giờ` : `${days} ngày`;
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

export function emailNotificationTypeLabel(type: EmailNotificationType | string): string {
  switch (type) {
    case 'event_published':
      return 'Công bố sự kiện mới';
    case 'attendee_application_received':
      return 'Đã nhận đơn tham dự';
    case 'attendee_application_reviewed':
      return 'Kết quả duyệt đơn tham dự';
    case 'waitlist_joined':
      return 'Vào danh sách chờ';
    case 'waitlist_promoted':
      return 'Chuyển từ danh sách chờ sang chờ duyệt';
    case 'extra_slot_allocated':
      return 'Cấp suất xét duyệt bổ sung';
    case 'speaker_fallback_unavailable':
      return 'Dự phòng tham dự không khả dụng';
    case 'speaker_submission_received':
      return 'Đã nhận đề xuất trình bày';
    case 'speaker_submission_reviewed':
      return 'Kết quả đề xuất trình bày';
    case 'speaker_submission_revoked':
      return 'Thu hồi bài trình bày';
    case 'speaker_submission_revision_requested':
      return 'Yêu cầu chỉnh sửa đề xuất trình bày';
    case 'event_cancelled':
      return 'Sự kiện đã hủy';
    case 'event_schedule_changed':
      return 'Cập nhật lịch/địa điểm sự kiện';
    case 'event_reminder_24h':
      return 'Nhắc lịch sự kiện (24h)';
    case 'admin_stalled_pending_alert':
      return 'Cảnh báo đơn chờ duyệt quá hạn (Admin)';
    case 'event_announcement':
      return 'Thông báo ban tổ chức';
    default:
      return type;
  }
}

export function announcementAudienceLabel(audience: 'all_confirmed' | 'confirmed_attendees' | 'approved_speakers' | string): string {
  switch (audience) {
    case 'all_confirmed':
      return 'Tất cả người tham dự & diễn giả đã duyệt';
    case 'confirmed_attendees':
      return 'Chỉ người tham dự đã xác nhận';
    case 'approved_speakers':
      return 'Chỉ diễn giả đã duyệt';
    default:
      return audience;
  }
}

const CLONE_TITLE_SUFFIX = ' (Bản sao)';
const CLONE_TITLE_MAX_CHARS = 200;

/**
 * Builds the default cloned event title (`<= 200` Unicode scalar values and UTF-16 code units),
 * matching `events::Model::default_clone_title_from` on the backend.
 */
export function buildDefaultCloneTitle(sourceTitle: string): string {
  const cleaned = replaceControlCharsWithSpace(sourceTitle).replace(/\s+/g, ' ').trim();
  const suffixChars = Array.from(CLONE_TITLE_SUFFIX).length; // 10
  const maxBaseChars = CLONE_TITLE_MAX_CHARS - suffixChars; // 190
  let codePoints = Array.from(cleaned).slice(0, maxBaseChars);
  while (codePoints.length > 0 && codePoints.join('').length + CLONE_TITLE_SUFFIX.length > CLONE_TITLE_MAX_CHARS) {
    codePoints = codePoints.slice(0, -1);
  }
  const base = codePoints.join('').trimEnd();
  return base.length === 0 ? 'Bản sao sự kiện' : `${base}${CLONE_TITLE_SUFFIX}`;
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
 * Formats event duration in Vietnamese (e.g. `2 giờ`, `2 giờ 30 phút`, `45 phút`).
 */
export function formatDurationLabel(startsAt: string, endsAt: string): string {
  const start = parseInstant(startsAt);
  const end = parseInstant(endsAt);
  if (!start || !end || end.getTime() <= start.getTime()) return '—';
  const totalMinutes = Math.round((end.getTime() - start.getTime()) / 60_000);
  if (totalMinutes < 60) {
    return `${Math.max(1, totalMinutes)} phút`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (minutes === 0) {
    return `${hours} giờ`;
  }
  return `${hours} giờ ${minutes} phút`;
}

export function emailSkippedReasonLabel(reason: string | null | undefined): string | null {
  if (!reason) return null;
  switch (reason) {
    case 'email_ownership_unproven':
      return 'Chưa xác minh quyền sở hữu hộp thư';
    case 'recipient_opted_out':
    case 'opted_out':
    case 'unsubscribed':
      return 'Người nhận đã tắt thông báo';
    case 'user_not_active':
    case 'user_inactive':
    case 'user_suspended':
    case 'user_deactivated':
      return 'Tài khoản người nhận không hoạt động';
    case 'email_not_verified':
      return 'Email chưa xác nhận';
    case 'event_not_published':
    case 'event_status_changed':
      return 'Trạng thái sự kiện đã thay đổi';
    case 'event_already_started':
      return 'Sự kiện đã bắt đầu';
    case 'superseded_schedule_revision':
      return 'Lịch sự kiện đã có bản cập nhật mới hơn';
    case 'participation_status_changed':
    case 'submission_status_changed':
      return 'Trạng thái đăng ký/đề xuất đã thay đổi';
    case 'application_status_changed':
      return 'Trạng thái đơn đăng ký đã thay đổi';
    case 'fallback_status_changed':
      return 'Trạng thái dự phòng đã thay đổi';
    case 'allocation_status_changed':
      return 'Trạng thái suất bổ sung đã thay đổi';
    case 'stalled_backlog_cleared':
      return 'Không còn đơn chờ quá hạn';
    default:
      return reason;
  }
}

export function userStatusLabel(status: string): string {
  switch (status) {
    case 'active':
      return 'Hoạt động';
    case 'suspended':
      return 'Tạm khóa';
    case 'deactivated':
      return 'Đã đóng';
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
