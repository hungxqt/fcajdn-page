import type { EventView } from '@/types/api';

/**
 * Check-in and every live interaction (Q&A, polls, reactions, presence) open this long before
 * the start and close when the event ends. Mirrors `CHECK_IN_EARLY_HOURS` and
 * `events::Model::live_window_*` on the backend, which enforce the same window.
 */
export const LIVE_WINDOW_LEAD_MS = 2 * 60 * 60 * 1000;

/** Where the event is in its life, from status and time together. */
export type EventPhase = 'draft' | 'upcoming' | 'live' | 'ended' | 'cancelled';

/** Attendee registration state, independent of the publish status and the event phase. */
export type RegistrationPhase = 'not_open' | 'open' | 'closed';

export type TimelineEvent = Pick<
  EventView,
  | 'status'
  | 'starts_at'
  | 'ends_at'
  | 'registration_opens_at'
  | 'registration_closes_at'
  | 'speaker_application_window'
>;

export interface EventTimeline {
  phase: EventPhase;
  /** `starts_at` has passed. */
  started: boolean;
  /** Completed, or `ends_at` has passed (the completion task runs every few minutes). */
  ended: boolean;
  /** Published, check-in has opened and the event has not ended: live features may run. */
  liveWindowOpen: boolean;
  registration: RegistrationPhase;
  registrationOpensAt: string | null;
  /** The effective deadline: the registration deadline, or the start when none is set. */
  registrationClosesAt: string;
  speakerProposalsOpen: boolean;
}

function ms(value: string | null | undefined): number {
  if (!value) return Number.NaN;
  return Date.parse(value);
}

/** The instant live features open: two hours before the start. */
export function liveWindowOpensAtMs(event: Pick<EventView, 'starts_at'>): number {
  return ms(event.starts_at) - LIVE_WINDOW_LEAD_MS;
}

/**
 * Derive phase, registration and speaker-proposal state from the event and the clock. The
 * server computes the same windows (`registration_window`, `speaker_application_window`) at
 * response time; deriving them here keeps an open page correct when a boundary passes.
 */
export function eventTimeline(event: TimelineEvent, nowMs: number): EventTimeline {
  const startsMs = ms(event.starts_at);
  const endsMs = ms(event.ends_at);
  const started = Number.isFinite(startsMs) && startsMs <= nowMs;
  const isPublished = event.status === 'published';
  const ended = event.status === 'completed' || (isPublished && Number.isFinite(endsMs) && endsMs <= nowMs);

  const registrationClosesAt = event.registration_closes_at ?? event.starts_at;
  const opensMs = ms(event.registration_opens_at);
  const closesMs = Math.min(ms(registrationClosesAt), startsMs);
  let registration: RegistrationPhase = 'closed';
  if (isPublished && !started && nowMs < closesMs) {
    registration = Number.isFinite(opensMs) && nowMs < opensMs ? 'not_open' : 'open';
  }

  const speakerWindow = event.speaker_application_window;
  const speakerDeadlineMs = ms(speakerWindow?.closes_at ?? event.starts_at);
  const speakerProposalsOpen = Boolean(
    isPublished && speakerWindow?.enabled && !started && nowMs < speakerDeadlineMs,
  );

  const liveWindowOpen = isPublished && !ended && liveWindowOpensAtMs(event) <= nowMs;

  let phase: EventPhase;
  if (event.status === 'draft') phase = 'draft';
  else if (event.status === 'cancelled') phase = 'cancelled';
  else if (ended) phase = 'ended';
  else if (started) phase = 'live';
  else phase = 'upcoming';

  return {
    phase,
    started,
    ended,
    liveWindowOpen,
    registration,
    registrationOpensAt: event.registration_opens_at,
    registrationClosesAt,
    speakerProposalsOpen,
  };
}

/** The next instant at which `eventTimeline` can change, or `null` when nothing is pending. */
export function nextTimelineBoundaryMs(event: TimelineEvent, nowMs: number): number | null {
  if (event.status !== 'published') return null;
  const candidates = [
    ms(event.registration_opens_at),
    ms(event.registration_closes_at),
    ms(event.speaker_application_window?.closes_at),
    liveWindowOpensAtMs(event),
    ms(event.starts_at),
    ms(event.ends_at),
  ].filter((value) => Number.isFinite(value) && value > nowMs);
  return candidates.length > 0 ? Math.min(...candidates) : null;
}

export type EventStatusTone = 'ink' | 'neutral' | 'outline' | 'destructive';
export type EventStatusKind =
  | 'draft'
  | 'upcoming'
  | 'registration_open'
  | 'registration_closed'
  | 'starting_soon'
  | 'live'
  | 'ended'
  | 'completed'
  | 'cancelled';

export interface EventStatusDescriptor {
  kind: EventStatusKind;
  label: string;
  tone: EventStatusTone;
}

/** The single status shown on the event page. Registration wins while it is open. */
export function eventStatusDescriptor(event: Pick<EventView, 'status'>, timeline: EventTimeline): EventStatusDescriptor {
  switch (timeline.phase) {
    case 'draft':
      return { kind: 'draft', label: 'Draft', tone: 'outline' };
    case 'cancelled':
      return { kind: 'cancelled', label: 'Canceled', tone: 'destructive' };
    case 'ended':
      return event.status === 'completed'
        ? { kind: 'completed', label: 'Completed', tone: 'neutral' }
        : { kind: 'ended', label: 'Ended', tone: 'neutral' };
    case 'live':
      return { kind: 'live', label: 'Live', tone: 'ink' };
    case 'upcoming':
      if (timeline.registration === 'open') return { kind: 'registration_open', label: 'Registration open', tone: 'outline' };
      if (timeline.liveWindowOpen) return { kind: 'starting_soon', label: 'Starting soon', tone: 'outline' };
      if (timeline.registration === 'not_open') return { kind: 'upcoming', label: 'Upcoming', tone: 'outline' };
      return { kind: 'registration_closed', label: 'Registration closed', tone: 'neutral' };
  }
}

/** `off`: not shown; `live`: interactive; `archive`: read-only results after the event. */
export type LiveFeatureMode = 'off' | 'live' | 'archive';

export interface LiveFeatureAvailability {
  qa: LiveFeatureMode;
  polls: LiveFeatureMode;
  /** Live reactions and presence (`live_engagement_enabled`). Never shown after the event. */
  engagement: boolean;
}

const NO_LIVE_FEATURES: LiveFeatureAvailability = { qa: 'off', polls: 'off', engagement: false };

/**
 * Which live features the page shows. A feature needs its organizer flag and the live window;
 * reaching the start time alone turns nothing on. Polls have no event flag: the organizer opens
 * each poll, and the panel renders only polls that exist.
 */
export function liveFeatureAvailability(
  event: Pick<EventView, 'status' | 'qa_enabled' | 'live_engagement_enabled'>,
  timeline: EventTimeline,
): LiveFeatureAvailability {
  if (event.status === 'draft' || event.status === 'cancelled') return NO_LIVE_FEATURES;
  if (timeline.liveWindowOpen) {
    return {
      qa: event.qa_enabled ? 'live' : 'off',
      polls: 'live',
      engagement: event.live_engagement_enabled,
    };
  }
  if (timeline.ended) {
    return { qa: event.qa_enabled ? 'archive' : 'off', polls: 'archive', engagement: false };
  }
  return NO_LIVE_FEATURES;
}

/** `add` before the start; `update` lets a cancelled event replace an entry added earlier. */
export type CalendarAction = 'add' | 'update' | null;

export function calendarAction(timeline: EventTimeline): CalendarAction {
  if (timeline.phase === 'cancelled') return 'update';
  if (timeline.phase === 'upcoming') return 'add';
  return null;
}
