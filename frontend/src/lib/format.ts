import type {
  ApproveBlockedReason,
  EventStatus,
  LocationType,
  LocationView,
  RegistrationStatus,
  SubmissionStatus,
} from '../types/api';

export function formatEventDateTime(iso: string | null | undefined, timeZone?: string | null): string {
  if (!iso) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  try {
    const formatter = new Intl.DateTimeFormat('vi-VN', {
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
      timeZone: timeZone || undefined,
    });
    const text = formatter.format(date);
    return timeZone ? `${text} (${timeZone})` : text;
  } catch {
    return date.toLocaleString('vi-VN');
  }
}

export function formatDateRange(startsAt: string, endsAt: string, timeZone?: string | null): string {
  const start = new Date(startsAt);
  const end = new Date(endsAt);
  if (Number.isNaN(start.getTime()) || Number.isNaN(end.getTime())) {
    return `${startsAt} – ${endsAt}`;
  }
  try {
    const tz = timeZone || 'Asia/Ho_Chi_Minh';
    const dayFmt = new Intl.DateTimeFormat('vi-VN', {
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      timeZone: tz,
    });
    const timeFmt = new Intl.DateTimeFormat('vi-VN', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
      timeZone: tz,
    });
    const startDay = dayFmt.format(start);
    const endDay = dayFmt.format(end);
    if (startDay === endDay) {
      return `${startDay}, ${timeFmt.format(start)} – ${timeFmt.format(end)} (${tz})`;
    }
    return `${startDay} ${timeFmt.format(start)} – ${endDay} ${timeFmt.format(end)} (${tz})`;
  } catch {
    return `${start.toLocaleString('vi-VN')} – ${end.toLocaleString('vi-VN')}`;
  }
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function toDatetimeLocalValue(iso: string | null | undefined): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function toIsoUtcOrNull(localValue: string): string | null {
  const trimmed = localValue.trim();
  if (!trimmed) return null;
  const d = new Date(trimmed);
  if (Number.isNaN(d.getTime())) return null;
  return d.toISOString();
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
    (status === 'pending' || status === 'registered') &&
    (eventStatus === 'cancelled' || eventStatus === 'completed')
  ) {
    return `event_${eventStatus}`;
  }
  if (status === 'pending' && eventStatus === 'published' && startsAt) {
    const startMs = new Date(startsAt).getTime();
    if (!Number.isNaN(startMs) && startMs <= nowMs) {
      return 'application_expired';
    }
  }
  return status;
}

export function registrationStatusLabel(
  effectiveStatus: string,
  rawStatus?: RegistrationStatus,
): string {
  switch (effectiveStatus) {
    case 'pending':
      return 'Chờ duyệt';
    case 'registered':
      return 'Đã được duyệt';
    case 'rejected':
      return 'Bị từ chối';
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
      return 'outline';
    default:
      return 'neutral';
  }
}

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
