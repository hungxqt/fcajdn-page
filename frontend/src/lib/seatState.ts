import type { EventSummaryView } from '@/types/api';
import { eventStatusText } from '@/lib/eventFormat';

export type SeatTone = 'success' | 'warning' | 'error' | 'neutral';

/** Public event cards show registration state, never internal attendee counts. */
export function seatState(event: EventSummaryView): { text: string; tone: SeatTone } {
  if (event.status !== 'published') return { text: eventStatusText(event.status), tone: 'neutral' };
  return event.registration_window?.is_open
    ? { text: 'Applications open', tone: 'success' }
    : { text: 'Applications closed', tone: 'neutral' };
}

export const seatToneClass: Record<SeatTone, string> = {
  success: 'border-status-success-border bg-status-success-surface text-status-success-text',
  warning: 'border-status-warning-border bg-status-warning-surface text-status-warning-text',
  error: 'border-status-error-ring bg-status-error-surface text-status-error-text',
  neutral: 'border-border-hairline bg-surface-muted text-text-muted',
};
