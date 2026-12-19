export const EVENT_FEEDBACK_ID = 'feedback';
export const EVENT_FEEDBACK_HASH = `#${EVENT_FEEDBACK_ID}`;

export type EventQrMode = 'poll' | 'feedback';

export function eventQrLink(eventId: string, mode: EventQrMode) {
  const path = `/events/${encodeURIComponent(eventId)}${mode === 'feedback' ? EVENT_FEEDBACK_HASH : ''}`;
  const origin = typeof window === 'undefined' ? '' : window.location.origin;
  return {
    path,
    url: `${origin}${path}`,
    label: mode === 'feedback' ? 'Event feedback QR code' : 'Live poll QR code',
    prompt: mode === 'feedback' ? 'Scan to share feedback' : 'Scan to vote',
  };
}
