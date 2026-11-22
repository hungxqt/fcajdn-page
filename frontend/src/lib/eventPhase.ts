import type { EventSummaryView, LocationType, LocationView } from '@/types/api';

/** True once the event has ended, or when it is completed or cancelled. */
export function isPastEvent(event: Pick<EventSummaryView, 'status' | 'ends_at'>, nowMs: number = Date.now()): boolean {
  if (event.status === 'completed' || event.status === 'cancelled') return true;
  const endsAt = new Date(event.ends_at).getTime();
  return !Number.isNaN(endsAt) && endsAt < nowMs;
}

/** Tag colours per format; only used while the event is upcoming. */
export const formatToneClass: Record<LocationType, string> = {
  in_person: 'border-format-in-person-border bg-format-in-person-surface text-format-in-person-text',
  online: 'border-format-online-border bg-format-online-surface text-format-online-text',
  hybrid: 'border-format-hybrid-border bg-format-hybrid-surface text-format-hybrid-text',
};

export const pastToneClass = 'border-border-hairline bg-surface-muted text-text-muted';

/** Venue text without a format prefix (the format tag already says it). */
export function venueText(location: LocationView): string {
  if (location.type === 'online') return 'Online';
  const venue = [location.venue_name, location.venue_address].filter(Boolean).join(' - ');
  return venue || (location.type === 'hybrid' ? 'Hybrid' : 'In person');
}
