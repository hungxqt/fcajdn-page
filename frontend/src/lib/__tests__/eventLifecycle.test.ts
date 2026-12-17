import { describe, expect, it } from 'vitest';
import {
  calendarAction,
  eventStatusDescriptor,
  eventTimeline,
  liveFeatureAvailability,
  nextTimelineBoundaryMs,
  type TimelineEvent,
} from '../eventLifecycle';

const HOUR = 60 * 60 * 1000;
const STARTS = Date.parse('2027-12-11T02:00:00Z');
const ENDS = Date.parse('2027-12-11T10:00:00Z');

function event(overrides: Partial<TimelineEvent> = {}): TimelineEvent {
  return {
    status: 'published',
    starts_at: new Date(STARTS).toISOString(),
    ends_at: new Date(ENDS).toISOString(),
    registration_opens_at: new Date(STARTS - 20 * 24 * HOUR).toISOString(),
    registration_closes_at: new Date(STARTS - 24 * HOUR).toISOString(),
    speaker_application_window: { enabled: true, closes_at: new Date(STARTS - 48 * HOUR).toISOString(), is_open: true },
    ...overrides,
  };
}

const flags = { qa_enabled: true, live_engagement_enabled: true };

describe('eventTimeline', () => {
  it('separates publish status, registration state and event phase', () => {
    const notOpen = eventTimeline(event(), STARTS - 30 * 24 * HOUR);
    expect(notOpen).toMatchObject({ phase: 'upcoming', registration: 'not_open', speakerProposalsOpen: true, liveWindowOpen: false });

    const open = eventTimeline(event(), STARTS - 10 * 24 * HOUR);
    expect(open).toMatchObject({ phase: 'upcoming', registration: 'open' });

    const closed = eventTimeline(event(), STARTS - 12 * HOUR);
    expect(closed).toMatchObject({ phase: 'upcoming', registration: 'closed', speakerProposalsOpen: false, liveWindowOpen: false });

    const doorsOpen = eventTimeline(event(), STARTS - HOUR);
    expect(doorsOpen).toMatchObject({ phase: 'upcoming', liveWindowOpen: true, started: false });

    const live = eventTimeline(event(), STARTS + HOUR);
    expect(live).toMatchObject({ phase: 'live', started: true, ended: false, liveWindowOpen: true, registration: 'closed' });

    const endedNotYetCompleted = eventTimeline(event(), ENDS + 60_000);
    expect(endedNotYetCompleted).toMatchObject({ phase: 'ended', ended: true, liveWindowOpen: false });
  });

  it('uses the start as the registration deadline when none is set', () => {
    const timeline = eventTimeline(event({ registration_opens_at: null, registration_closes_at: null }), STARTS - 3 * HOUR);
    expect(timeline.registration).toBe('open');
    expect(timeline.registrationClosesAt).toBe(new Date(STARTS).toISOString());
  });

  it('never opens registration or proposals for drafts, cancelled or completed events', () => {
    for (const status of ['draft', 'cancelled', 'completed'] as const) {
      const timeline = eventTimeline(event({ status }), STARTS - 10 * 24 * HOUR);
      expect(timeline.registration).toBe('closed');
      expect(timeline.speakerProposalsOpen).toBe(false);
      expect(timeline.liveWindowOpen).toBe(false);
    }
    expect(eventTimeline(event({ status: 'draft' }), STARTS).phase).toBe('draft');
    expect(eventTimeline(event({ status: 'cancelled' }), STARTS).phase).toBe('cancelled');
    expect(eventTimeline(event({ status: 'completed' }), STARTS - HOUR).phase).toBe('ended');
  });

  it('keeps speaker proposals closed when the organizer turned them off', () => {
    const timeline = eventTimeline(
      event({ speaker_application_window: { enabled: false, closes_at: null, is_open: false } }),
      STARTS - 10 * 24 * HOUR,
    );
    expect(timeline.speakerProposalsOpen).toBe(false);
  });
});

describe('eventStatusDescriptor', () => {
  const label = (overrides: Partial<TimelineEvent>, nowMs: number) => {
    const e = event(overrides);
    return eventStatusDescriptor(e, eventTimeline(e, nowMs)).label;
  };

  it('names one status per phase', () => {
    expect(label({}, STARTS - 30 * 24 * HOUR)).toBe('Upcoming');
    expect(label({}, STARTS - 10 * 24 * HOUR)).toBe('Registration open');
    expect(label({}, STARTS - 12 * HOUR)).toBe('Registration closed');
    expect(label({}, STARTS - HOUR)).toBe('Starting soon');
    expect(label({}, STARTS + HOUR)).toBe('Live');
    expect(label({}, ENDS + HOUR)).toBe('Ended');
    expect(label({ status: 'completed' }, ENDS + HOUR)).toBe('Completed');
    expect(label({ status: 'cancelled' }, STARTS)).toBe('Canceled');
    expect(label({ status: 'draft' }, STARTS)).toBe('Draft');
  });
});

describe('liveFeatureAvailability', () => {
  const availability = (overrides: Partial<TimelineEvent>, nowMs: number, featureFlags = flags) => {
    const e = { ...event(overrides), ...featureFlags };
    return liveFeatureAvailability(e, eventTimeline(e, nowMs));
  };

  it('keeps every live feature off before check-in opens, whatever the flags say', () => {
    expect(availability({}, STARTS - 3 * HOUR)).toEqual({ qa: 'off', polls: 'off', engagement: false });
  });

  it('turns on only what the organizer enabled during the live window', () => {
    expect(availability({}, STARTS + HOUR)).toEqual({ qa: 'live', polls: 'live', engagement: true });
    expect(availability({}, STARTS + HOUR, { qa_enabled: false, live_engagement_enabled: false })).toEqual({
      qa: 'off',
      polls: 'live',
      engagement: false,
    });
  });

  it('shows read-only results after the event and nothing live', () => {
    expect(availability({}, ENDS + HOUR)).toEqual({ qa: 'archive', polls: 'archive', engagement: false });
    expect(availability({ status: 'completed' }, ENDS + HOUR, { qa_enabled: false, live_engagement_enabled: true })).toEqual({
      qa: 'off',
      polls: 'archive',
      engagement: false,
    });
  });

  it('offers nothing for drafts and cancelled events', () => {
    expect(availability({ status: 'draft' }, STARTS + HOUR)).toEqual({ qa: 'off', polls: 'off', engagement: false });
    expect(availability({ status: 'cancelled' }, STARTS + HOUR)).toEqual({ qa: 'off', polls: 'off', engagement: false });
  });
});

describe('calendarAction and boundaries', () => {
  it('offers the calendar file before the start and an update for a cancelled event', () => {
    expect(calendarAction(eventTimeline(event(), STARTS - HOUR))).toBe('add');
    expect(calendarAction(eventTimeline(event(), STARTS + HOUR))).toBeNull();
    expect(calendarAction(eventTimeline(event({ status: 'completed' }), ENDS + HOUR))).toBeNull();
    expect(calendarAction(eventTimeline(event({ status: 'cancelled' }), STARTS - HOUR))).toBe('update');
  });

  it('schedules the next re-render at the next boundary, including the registration opening', () => {
    const e = event();
    expect(nextTimelineBoundaryMs(e, STARTS - 30 * 24 * HOUR)).toBe(Date.parse(e.registration_opens_at!));
    expect(nextTimelineBoundaryMs(e, STARTS - 36 * HOUR)).toBe(Date.parse(e.registration_closes_at!));
    expect(nextTimelineBoundaryMs(e, STARTS - 12 * HOUR)).toBe(STARTS - 2 * HOUR);
    expect(nextTimelineBoundaryMs(e, STARTS + HOUR)).toBe(ENDS);
    expect(nextTimelineBoundaryMs(e, ENDS + HOUR)).toBeNull();
    expect(nextTimelineBoundaryMs(event({ status: 'cancelled' }), STARTS - HOUR)).toBeNull();
  });
});
