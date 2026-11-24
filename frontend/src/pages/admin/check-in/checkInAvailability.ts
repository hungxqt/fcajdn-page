import { formatEventDateTime } from '../../../lib/format';
import { computeCheckInWindowBounds } from '../../../lib/tickets';
import type { EventSummaryView } from '../../../types/api';

export function describeEventAdmissionAvailability(
  event: Pick<EventSummaryView, 'status' | 'starts_at' | 'ends_at'>,
): {
  hardBlocked: boolean;
  notice: string | null;
} {
  if (event.status === 'draft') {
    return {
      hardBlocked: true,
      notice: 'Event is a draft. Check-in is not open yet.',
    };
  }
  if (event.status === 'cancelled') {
    return {
      hardBlocked: true,
      notice:
        'Event was canceled. New check-ins are not possible.' +
        ' Check-in history is kept below.',
    };
  }
  if (event.status === 'completed') {
    return {
      hardBlocked: true,
      notice:
        'Event has ended. Check-in is closed.' +
        ' You can still review the check-in history.',
    };
  }

  const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
  const nowMs = Date.now();
  if (opensAtIso && nowMs < new Date(opensAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice:
        `Check-in is scheduled to open at ${formatEventDateTime(opensAtIso)}` +
        ' (2 hours before the start). The server checks against UTC.',
    };
  }
  if (closesAtIso && nowMs >= new Date(closesAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice:
        `The check-in window ended at ${formatEventDateTime(closesAtIso)}.` +
        ' The server will reject new check-ins.',
    };
  }
  return { hardBlocked: false, notice: null };
}

