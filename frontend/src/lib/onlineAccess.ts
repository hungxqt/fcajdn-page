import type { EventView } from '@/types/api';

/**
 * Whether this viewer may use the event's joining link: organizers, confirmed attendees and
 * approved speakers. The API withholds `online_url` from everyone else; checking here as well
 * keeps the page from showing a link that arrives unexpectedly.
 */
export function canViewOnlineUrl(event: Pick<EventView, 'viewer'>): boolean {
  const viewer = event.viewer;
  const participations = [viewer?.attendee_participation, viewer?.speaker_participation, viewer?.participation];
  return Boolean(
    viewer?.can_manage ||
      participations.some(
        (participation) =>
          (participation?.type === 'attendee' && participation.status === 'registered') ||
          (participation?.type === 'speaker' && participation.status === 'approved'),
      ),
  );
}

/** The joining link of an online or hybrid event, or `null` when this viewer may not use it. */
export function visibleOnlineUrl(event: Pick<EventView, 'location' | 'viewer'>): string | null {
  if (event.location.type === 'in_person' || !canViewOnlineUrl(event)) return null;
  return event.location.online_url ?? null;
}
