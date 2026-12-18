import { DEFAULT_DISPLAY_TIME_ZONE } from '../../lib/format';
import type { AdminEventView, EventMutationPayload, EventPatchPayload } from '../../types/api';

/** The saved event in the shape the form submits, so the two compare field by field. */
export function savedEventPayload(event: AdminEventView): EventMutationPayload {
  const { location } = event;
  return {
    title: event.title,
    description: event.description,
    starts_at: event.starts_at,
    ends_at: event.ends_at,
    timezone: event.timezone || DEFAULT_DISPLAY_TIME_ZONE,
    location: {
      type: location.type,
      venue_name: location.type === 'online' ? null : location.venue_name ?? null,
      venue_address: location.type === 'online' ? null : location.venue_address ?? null,
      online_url: location.type === 'in_person' ? null : location.online_url ?? null,
    },
    capacity: event.capacity,
    registration_opens_at: event.registration_opens_at,
    registration_closes_at: event.registration_closes_at,
    selection_criteria_note: event.selection_criteria_note,
    speaker_applications_enabled: event.speaker_application_window.enabled,
    speaker_application_closes_at: event.speaker_application_window.closes_at,
    speaker_materials_closes_at: event.speaker_materials_closes_at,
    max_speakers: event.max_speakers,
    series_id: event.series?.id ?? null,
    topic_tags: event.topic_tags,
    qa_enabled: event.qa_enabled,
    qa_require_check_in: event.qa_require_check_in,
    networking_directory_enabled: event.networking_directory_enabled,
    live_engagement_enabled: event.live_engagement_enabled,
    rsvp_reconfirmation_enabled: event.rsvp_reconfirmation_enabled,
    rsvp_reconfirmation_lead_hours: event.rsvp_reconfirmation_lead_hours,
    rsvp_reconfirmation_auto_release_enabled: event.rsvp_reconfirmation_auto_release_enabled,
    rsvp_reconfirmation_deadline_hours: event.rsvp_reconfirmation_deadline_hours,
  };
}

const SCHEDULE_FIELDS = [
  'starts_at',
  'ends_at',
  'registration_opens_at',
  'registration_closes_at',
  'speaker_application_closes_at',
  'speaker_materials_closes_at',
] as const;

/** Structural equality for JSON values; object key order does not matter. */
function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (Array.isArray(a) || Array.isArray(b)) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((item, i) => sameJson(item, b[i]));
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') {
    const left = a as Record<string, unknown>;
    const right = b as Record<string, unknown>;
    const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
    return [...keys].every((key) => sameJson(left[key] ?? null, right[key] ?? null));
  }
  return false;
}

/**
 * The fields of `payload` that differ from the saved event. Sending only these means an edit
 * never overwrites a setting someone else saved meanwhile, and a switch the form hides is never
 * reset as a side effect. `timezone` travels with any schedule change, and a new zone carries
 * the start and end it was reviewed with. `venue_capacity_limit` is already set only when it
 * changed.
 */
export function changedEventFields(payload: EventMutationPayload, saved: AdminEventView): EventPatchPayload {
  const baseline = savedEventPayload(saved) as unknown as Record<string, unknown>;
  const changed: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(payload)) {
    if (value === undefined) continue;
    if (key === 'venue_capacity_limit' || !sameJson(value, baseline[key])) {
      changed[key] = value;
    }
  }
  const zoneChanged = 'timezone' in changed;
  if (SCHEDULE_FIELDS.some((field) => field in changed) && payload.timezone) {
    changed.timezone = payload.timezone;
  }
  if (zoneChanged) {
    changed.starts_at = payload.starts_at;
    changed.ends_at = payload.ends_at;
  }
  return changed as EventPatchPayload;
}
