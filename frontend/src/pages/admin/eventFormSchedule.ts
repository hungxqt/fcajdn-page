import { locationTypeLabel } from "../../lib/format";
import type { EventMutationPayload, EventView } from "../../types/api";

const scheduleLabels = {
  starts_at: "Start time",
  ends_at: "End time",
  registration_opens_at: "Registration opens",
  registration_closes_at: "Registration deadline",
  speaker_application_closes_at: "Speaker proposal deadline",
  speaker_materials_closes_at: "Slide submission and edit deadline",
};

export type ScheduleField = keyof typeof scheduleLabels;
export type ScheduleInstants = Record<ScheduleField, string | null>;

function subMilliseconds(iso: string) {
  return /\.\d{3}(\d+)(?:Z|[+-]\d\d:\d\d)$/i.exec(iso)?.[1] ?? "";
}

export function compareInstants(left: string, right: string) {
  return Date.parse(left) - Date.parse(right)
    || Number("0." + subMilliseconds(left)) - Number("0." + subMilliseconds(right));
}

export function addDuration(iso: string, minutes: number) {
  const end = new Date(Date.parse(iso) + minutes * 60_000).toISOString();
  return end.slice(0, -1) + subMilliseconds(iso) + "Z";
}

function localMoment(iso: string, timeZone: string) {
  const date = new Date(iso);
  const day = new Intl.DateTimeFormat("en-US", {
    timeZone, year: "numeric", month: "short", day: "numeric",
  }).format(date);
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone, hour: "numeric", minute: "2-digit", hourCycle: "h12",
    timeZoneName: "shortOffset",
  }).formatToParts(date);
  const offset = parts.find((part) => part.type === "timeZoneName")?.value ?? "";
  const time = parts.filter((part) => part.type !== "timeZoneName")
    .map((part) => part.value).join("").trim().replace(/\s+/g, " ");
  return { day, time, offset };
}

export function formatMoment(iso: string, timeZone: string) {
  const { day, time, offset } = localMoment(iso, timeZone);
  return `${day}, ${time} (${offset})`;
}

function durationText(milliseconds: number) {
  const totalMinutes = Math.floor(milliseconds / 60_000);
  if (totalMinutes === 0) return "less than a minute";
  const duration = {
    hour: Math.floor(totalMinutes / 60),
    minute: totalMinutes % 60,
  };
  const parts = Object.entries(duration).flatMap(([unit, value]) => value
    ? [new Intl.NumberFormat("en-US", { style: "unit", unit, unitDisplay: "long" }).format(value)]
    : []);
  return new Intl.ListFormat("en-US", { type: "conjunction" }).format(parts);
}

export function scheduleSummary(start: string | null, end: string | null, timeZone: string) {
  if (!start || !end || compareInstants(end, start) <= 0) return "";
  const from = localMoment(start, timeZone);
  const to = localMoment(end, timeZone);
  const startOffset = from.offset === to.offset ? "" : ` (${from.offset})`;
  const endDate = from.day === to.day ? "" : `${to.day}, `;
  const duration = durationText(Date.parse(end) - Date.parse(start));
  return `The event runs ${from.day}, ${from.time}${startOffset} to ${endDate}${to.time} (${to.offset}) for ${duration}.`;
}

const commonOrderRules = [
  ["ends_at", "starts_at", "after"],
  ["registration_closes_at", "starts_at", "at or before"],
  ["registration_opens_at", "registration_closes_at", "before"],
] as const;

const speakerOrderRules = [
  ["speaker_application_closes_at", "starts_at", "at or before"],
  ["speaker_materials_closes_at", "starts_at", "at or before"],
  ["speaker_application_closes_at", "registration_closes_at", "at or before"],
] as const;

export function scheduleOrderErrors(
  schedule: ScheduleInstants,
  timeZone: string,
  checkSpeakerDeadlines: boolean,
): Partial<Record<ScheduleField, string>> {
  const errors: Partial<Record<ScheduleField, string>> = {};
  const rules = checkSpeakerDeadlines ? [...commonOrderRules, ...speakerOrderRules] : commonOrderRules;
  for (const [field, other, relation] of rules) {
    const first = schedule[field];
    const second = schedule[other];
    if (!first || !second) continue;
    const order = compareInstants(first, second);
    const invalid = relation === "after" ? order <= 0 : relation === "before" ? order >= 0 : order > 0;
    if (invalid) {
      const message = `${scheduleLabels[field]} (${formatMoment(first, timeZone)}) must be ${relation} ${scheduleLabels[other]} (${formatMoment(second, timeZone)}).`;
      errors[field] = errors[field] ? `${errors[field]} ${message}` : message;
    }
  }
  return errors;
}

type RescheduleChange = { label: string; saved: string; proposed: string };

export function rescheduleChanges(
  event: EventView | null,
  start: string | null,
  end: string | null,
  timeZone: string,
  location: EventMutationPayload["location"],
  now: number,
): RescheduleChange[] {
  if (event?.status !== "published" || !start || !end || Date.parse(start) <= now) return [];
  const oldZone = event.timezone;
  const zoneChanged = oldZone !== timeZone;
  const changes: RescheduleChange[] = [];
  const savedMoment = (iso: string) => {
    try {
      return formatMoment(iso, oldZone);
    } catch {
      // Older events can have a time zone string that Intl does not recognize.
      return formatMoment(iso, "UTC");
    }
  };
  if (zoneChanged || compareInstants(start, event.starts_at) !== 0) {
    changes.push({
      label: scheduleLabels.starts_at,
      saved: savedMoment(event.starts_at),
      proposed: formatMoment(start, timeZone),
    });
  }
  if (zoneChanged || compareInstants(end, event.ends_at) !== 0) {
    changes.push({
      label: scheduleLabels.ends_at,
      saved: savedMoment(event.ends_at),
      proposed: formatMoment(end, timeZone),
    });
  }
  if (zoneChanged) changes.push({ label: "Time zone", saved: oldZone, proposed: timeZone });
  const old = event.location;
  if (old.type !== location.type || old.venue_name !== location.venue_name || old.venue_address !== location.venue_address) {
    const describe = ({ type, venue_name, venue_address }: typeof location) =>
      [locationTypeLabel(type), venue_name, venue_address].filter(Boolean).join(" · ");
    changes.push({ label: "Location", saved: describe(old), proposed: describe(location) });
  }
  return changes;
}
