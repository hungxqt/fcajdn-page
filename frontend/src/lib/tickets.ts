import type { TicketBlockedReason, ViewerParticipationType } from '../types/api';

const ASCII_WHITESPACE_EDGE = /^[ \t\r\n]+|[ \t\r\n]+$/g;
const TICKET_HEX_RE = /^[0-9A-F]{20}$/;
const QR_PAYLOAD_RE = /^EH1:[0-9A-F]{20}$/;

/**
 * Format a canonical 20-char ticket ID into 5 groups of 4 characters, preserving leading zeroes.
 */
export function formatTicketId(raw: string): string {
  const cleaned = raw.trim().toUpperCase().replace(/[ -]+/g, '');
  if (!TICKET_HEX_RE.test(cleaned)) {
    return raw;
  }
  return `${cleaned.slice(0, 4)}-${cleaned.slice(4, 8)}-${cleaned.slice(8, 12)}-${cleaned.slice(12, 16)}-${cleaned.slice(16, 20)}`;
}

/**
 * Normalize manual ticket input per Section 2:
 * - Bound input to 64 UTF-8 bytes
 * - Reject non-ASCII characters
 * - Trim surrounding ASCII whitespace
 * - Remove ASCII spaces and hyphens, uppercase ASCII letters
 * - Require exact `[0-9A-F]{20}`
 */
export function normalizeTicketIdInput(raw: string): string | null {
  if (new TextEncoder().encode(raw).length > 64) {
    return null;
  }
  for (let i = 0; i < raw.length; i += 1) {
    if (raw.charCodeAt(i) > 0x7f) {
      return null;
    }
  }
  const trimmed = raw.replace(ASCII_WHITESPACE_EDGE, '');
  const compact = trimmed.replace(/[ -]/g, '').toUpperCase();
  return TICKET_HEX_RE.test(compact) ? compact : null;
}

/**
 * Strictly validate an `EH1:` QR payload per Section 2 (exact 24 chars: `EH1:` + 20 uppercase hex).
 */
export function isValidTicketQrPayload(raw: string): boolean {
  if (typeof raw !== 'string' || raw.length !== 24) {
    return false;
  }
  return QR_PAYLOAD_RE.test(raw);
}

export function participationRoleLabel(role: ViewerParticipationType): string {
  return role === 'speaker' ? 'Diễn giả' : 'Người tham dự';
}

export function ticketBlockedReasonLabel(reason: TicketBlockedReason | string | null): string {
  switch (reason) {
    case 'participation_ineligible':
      return 'Đơn tham gia đã hủy, rút hoặc không còn ở trạng thái được duyệt.';
    case 'participant_suspended':
      return 'Tài khoản người tham gia đang bị tạm khóa.';
    case 'event_cancelled':
      return 'Sự kiện đã bị hủy nên vé không còn hiệu lực check-in.';
    case 'event_completed':
      return 'Sự kiện đã kết thúc.';
    case 'event_not_published':
      return 'Sự kiện chưa được công bố.';
    case 'event_ended':
      return 'Sự kiện đã qua thời gian kết thúc.';
    default:
      return 'Vé này hiện không còn đủ điều kiện check-in.';
  }
}

export function computeCheckInWindowBounds(startsAt: string, endsAt: string): {
  opensAtIso: string | null;
  closesAtIso: string | null;
} {
  const startMs = new Date(startsAt).getTime();
  const endMs = new Date(endsAt).getTime();
  if (Number.isNaN(startMs) || Number.isNaN(endMs)) {
    return { opensAtIso: null, closesAtIso: null };
  }
  const opensAtIso = new Date(startMs - 2 * 3600 * 1000).toISOString();
  const closesAtIso = new Date(endMs).toISOString();
  return { opensAtIso, closesAtIso };
}
