import type { EventSummaryView } from '@/types/api';
import { eventStatusText } from '@/lib/eventFormat';

export type SeatTone = 'success' | 'warning' | 'error' | 'neutral';

const LOW_SEAT_COUNT = 10;
const LOW_SEAT_RATIO = 0.2;

/** Seat availability label and colour tone for event cards. */
export function seatState(event: EventSummaryView): { text: string; tone: SeatTone } {
  if (event.status !== 'published') return { text: eventStatusText(event.status), tone: 'neutral' };
  const remaining = event.seats_remaining;
  if (remaining <= 0) {
    return event.registration_window?.waitlist_available
      ? { text: 'Waitlist open', tone: 'warning' }
      : { text: 'Full', tone: 'error' };
  }
  const label = `${remaining} ${remaining === 1 ? 'spot' : 'spots'} left`;
  const low = remaining <= LOW_SEAT_COUNT || (event.capacity > 0 && remaining / event.capacity <= LOW_SEAT_RATIO);
  return low ? { text: `Only ${label}`, tone: 'warning' } : { text: label, tone: 'success' };
}

export const seatToneClass: Record<SeatTone, string> = {
  success: 'border-status-success-border bg-status-success-surface text-status-success-text',
  warning: 'border-status-warning-border bg-status-warning-surface text-status-warning-text',
  error: 'border-status-error-ring bg-status-error-surface text-status-error-text',
  neutral: 'border-border-hairline bg-surface-muted text-text-muted',
};
