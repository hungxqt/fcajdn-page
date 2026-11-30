import { computeCheckInWindowBounds } from '../../../lib/tickets';
import type { EventSummaryView } from '../../../types/api';

export function describeEventAdmissionAvailability(
  event: Pick<EventSummaryView, 'status' | 'starts_at' | 'ends_at'>,
): {
  hardBlocked: boolean;
  canDownloadPack: boolean;
  notice: string | null;
} {
  if (event.status === 'draft') return { hardBlocked: true, canDownloadPack: false, notice: 'Event is a draft.' };
  if (event.status === 'cancelled') return { hardBlocked: true, canDownloadPack: false, notice: 'Event was canceled.' };
  if (event.status === 'completed') return { hardBlocked: true, canDownloadPack: false, notice: 'Event has ended. Check-in is closed.' };

  const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
  const nowMs = Date.now();
  if (opensAtIso && nowMs < Date.parse(opensAtIso)) {
    return { hardBlocked: true, canDownloadPack: true, notice: 'Check-in has not opened yet.' };
  }
  if (closesAtIso && nowMs >= Date.parse(closesAtIso)) {
    return { hardBlocked: true, canDownloadPack: false, notice: 'The check-in window has closed.' };
  }
  return { hardBlocked: false, canDownloadPack: true, notice: null };
}
