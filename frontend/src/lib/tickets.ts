import type { TicketBlockedReason, ViewerParticipationType } from '../types/api';

const ASCII_WHITESPACE_EDGE = /^[ \t\r\n]+|[ \t\r\n]+$/g;
const TICKET_HEX_RE = /^[0-9A-F]{20}$/;
const QR_PAYLOAD_RE = /^EH1:[0-9A-F]{20}$/;

/** Format a canonical 20-character ticket ID into five groups of four. */
export function formatTicketId(raw: string): string {
  const cleaned = raw.trim().toUpperCase().replace(/[ -]+/g, '');
  if (!TICKET_HEX_RE.test(cleaned)) return raw;
  return `${cleaned.slice(0, 4)}-${cleaned.slice(4, 8)}-${cleaned.slice(8, 12)}-${cleaned.slice(12, 16)}-${cleaned.slice(16, 20)}`;
}

export function normalizeTicketIdInput(raw: string): string | null {
  if (new TextEncoder().encode(raw).length > 64) return null;
  for (let i = 0; i < raw.length; i += 1) {
    if (raw.charCodeAt(i) > 0x7f) return null;
  }
  const trimmed = raw.replace(ASCII_WHITESPACE_EDGE, '');
  const compact = trimmed.replace(/[ -]/g, '').toUpperCase();
  return TICKET_HEX_RE.test(compact) ? compact : null;
}

export function isValidTicketQrPayload(raw: string): boolean {
  if (typeof raw !== 'string' || raw.length !== 24) return false;
  return QR_PAYLOAD_RE.test(raw);
}

export function participationRoleLabel(role: ViewerParticipationType): string {
  if (role === 'speaker') return 'Speaker';
  if (role === 'co_speaker') return 'Co-speaker';
  return 'Attendee';
}

export function ticketBlockedReasonLabel(reason: TicketBlockedReason | string | null): string {
  switch (reason) {
    case 'participation_ineligible': return 'This participation was canceled, withdrawn, or is no longer approved.';
    case 'participant_suspended': return 'The participant account is suspended.';
    case 'event_cancelled': return 'The event was canceled, so this ticket is no longer valid for check-in.';
    case 'event_completed': return 'The event has ended.';
    case 'event_not_published': return 'The event is not published.';
    case 'event_ended': return 'The event end time has passed.';
    default: return 'This ticket is no longer eligible for check-in.';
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
  return {
    opensAtIso: new Date(startMs - 2 * 3600 * 1000).toISOString(),
    closesAtIso: new Date(endMs).toISOString(),
  };
}
