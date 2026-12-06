import { describe, expect, it } from 'vitest';
import {
  attendeeKind,
  buildMyEvents,
  findMyEvent,
  splitMyEvents,
} from '../myEvents';
import type { RegistrationView, SpeakerSubmissionView } from '../../types/api';

const NOW = new Date('2026-11-23T05:00:00Z').getTime();
const HOUR = 3600_000;

function event(id: string, startOffsetH: number, durationH = 2, title = `Event ${id}`) {
  return {
    id,
    title,
    status: 'published' as const,
    starts_at: new Date(NOW + startOffsetH * HOUR).toISOString(),
    ends_at: new Date(NOW + (startOffsetH + durationH) * HOUR).toISOString(),
  };
}

function reg(id: string, ev: ReturnType<typeof event>, over: Partial<RegistrationView> = {}): RegistrationView {
  return {
    id,
    status: 'pending',
    effective_status: 'pending',
    applied_at: new Date(NOW - 24 * HOUR).toISOString(),
    registered_at: null,
    cancelled_at: null,
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: null,
    reconfirmation_status: 'not_requested',
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    rsvp_reconfirmation_enabled: true,
    reconfirmation_open_at: null,
    reconfirmation_auto_release_deadline_at: null,
    can_reconfirm: false,
    application: null,
    event: ev,
    ...over,
  };
}

function sub(id: string, ev: ReturnType<typeof event>, over: Partial<SpeakerSubmissionView> = {}): SpeakerSubmissionView {
  return {
    id,
    participation_id: `part-${id}`,
    event: { timezone: 'Asia/Ho_Chi_Minh', ...ev },
    topic_title: 'Serverless at scale',
    topic_description: null,
    speaker_bio: null,
    tags: [],
    estimated_duration_minutes: 30,
    notes_to_admin: null,
    status: 'pending',
    effective_status: 'pending',
    review_note: null,
    attendee_application_result: null,
    can_edit: true,
    can_manage_files: false,
    file: null,
    session_starts_at: null,
    session_ends_at: null,
    session_room: null,
    display_order: 0,
    speaker_share_slides: false,
    admin_share_slides_approved: false,
    speaker_allow_public_slides: false,
    admin_public_slides_approved: false,
    slides_shared_publicly: false,
    recording_url: null,
    repo_url: null,
    resources_locked_by_admin: false,
    submitted_at: new Date(NOW - 24 * HOUR).toISOString(),
    reviewed_at: null,
    updated_at: new Date(NOW - 24 * HOUR).toISOString(),
    ...over,
  };
}

describe('buildMyEvents', () => {
  it('attendee only: one entry with the attendee chip and no speaker', () => {
    const e1 = event('e1', 48);
    const [entry, ...rest] = buildMyEvents([reg('r1', e1, { status: 'registered', effective_status: 'registered' })], []);
    expect(rest).toHaveLength(0);
    expect(entry.attendee).toMatchObject({ kind: 'registered', label: 'Registered' });
    expect(entry.speaker).toBeNull();
    expect(entry.convertedToSpeaker).toBe(false);
  });

  it('speaker only: one entry with a speaker chip and no attendee', () => {
    const e1 = event('e1', 48);
    const [entry] = buildMyEvents([], [sub('s1', e1)]);
    expect(entry.attendee).toBeNull();
    expect(entry.speaker?.label).toBe('Speaker: Pending review');
    expect(entry.speaker?.submission.id).toBe('s1');
  });

  it('attendee and speaker on the same event are one card with both chips', () => {
    const e1 = event('e1', 48);
    const entries = buildMyEvents(
      [reg('r1', e1, { status: 'registered', effective_status: 'registered' })],
      [sub('s1', e1, { status: 'approved', effective_status: 'approved' })],
    );
    expect(entries).toHaveLength(1);
    expect(entries[0].attendee?.label).toBe('Registered');
    expect(entries[0].speaker?.label).toBe('Speaker: Approved');
    expect(entries[0].convertedToSpeaker).toBe(false);
  });

  it('folds a converted attendee row into the speaker chip and never shows a cancelled entry', () => {
    const e1 = event('e1', 48);
    const entries = buildMyEvents(
      [reg('r1', e1, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'converted_to_speaker', cancelled_at: new Date(NOW).toISOString() })],
      [sub('s1', e1, { status: 'approved', effective_status: 'approved' })],
    );
    expect(entries).toHaveLength(1);
    expect(entries[0].attendee).toBeNull();
    expect(entries[0].convertedToSpeaker).toBe(true);
    expect(entries[0].speaker?.label).toBe('Speaker: Approved - replaces attendee registration');
  });

  it('keeps the event when only a converted row is present, without a cancelled chip', () => {
    const e1 = event('e1', 48);
    const [entry] = buildMyEvents(
      [reg('r1', e1, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'converted_to_speaker' })],
      [],
    );
    expect(entry.attendee).toBeNull();
    expect(entry.convertedToSpeaker).toBe(true);
  });

  it('shows withdrawn and cancelled attendee rows as Canceled', () => {
    const e1 = event('e1', 48);
    const e2 = event('e2', 72);
    const entries = buildMyEvents(
      [
        reg('r1', e1, { status: 'cancelled', effective_status: 'cancelled', closed_reason: 'withdrawn' }),
        reg('r2', e2, { status: 'cancelled', effective_status: 'cancelled', registered_at: new Date(NOW).toISOString() }),
      ],
      [],
    );
    expect(entries.map((entry) => entry.attendee?.label)).toEqual(['Canceled', 'Canceled']);
  });

  it('maps rejected rows immediately to Not selected and revoked rows to Revoked', () => {
    const e1 = event('e1', 48);
    const [rejEntry] = buildMyEvents([reg('r1', e1, { status: 'rejected', effective_status: 'rejected', closed_reason: 'rejected_by_admin' })], []);
    expect(rejEntry.attendee?.kind).toBe('not_selected');
    expect(rejEntry.attendee?.label).toBe('Not selected');
    expect(JSON.stringify(rejEntry)).not.toMatch(/review_note/);

    const e2 = event('e2', 48);
    const [revEntry] = buildMyEvents([reg('r2', e2, { status: 'revoked', effective_status: 'revoked', closed_reason: 'revoked_by_admin' })], []);
    expect(revEntry.attendee?.kind).toBe('revoked');
    expect(revEntry.attendee?.label).toBe('Revoked');
  });

  it('maps expired and event-canceled effective statuses', () => {
    expect(attendeeKind(reg('r', event('e', 1), { status: 'pending', effective_status: 'application_expired' }))).toBe('expired');
    expect(attendeeKind(reg('r', event('e', 1), { status: 'registered', effective_status: 'event_cancelled' }))).toBe('event_canceled');
  });

  it('prefers a live attendee row over a closed one of the same event', () => {
    const e1 = event('e1', 48);
    const [entry] = buildMyEvents(
      [
        reg('old', e1, { status: 'cancelled', effective_status: 'cancelled', cancelled_at: new Date(NOW).toISOString() }),
        reg('new', e1, { status: 'registered', effective_status: 'registered' }),
      ],
      [],
    );
    expect(entry.attendee?.registration.id).toBe('new');
  });

  it('uses the event start as the end when a speaker submission has no end', () => {
    const e1 = { id: 'e1', title: 'T', status: 'published' as const, starts_at: new Date(NOW + HOUR).toISOString() };
    const [entry] = buildMyEvents([], [sub('s1', e1 as never)]);
    expect(entry.event.ends_at).toBe(e1.starts_at);
  });
});

describe('splitMyEvents', () => {
  it('splits by the end of the event and sorts Upcoming soonest first and Past newest first', () => {
    const entries = buildMyEvents(
      [
        reg('a', event('later', 100)),
        reg('b', event('soon', 10)),
        reg('c', event('ongoing', -1, 3)),
        reg('d', event('past-old', -200)),
        reg('e', event('past-new', -30)),
        reg('f', event('just-ended', -2, 2)),
      ],
      [],
    );
    const { upcoming, past } = splitMyEvents(entries, NOW);
    expect(upcoming.map((entry) => entry.eventId)).toEqual(['ongoing', 'soon', 'later']);
    expect(past.map((entry) => entry.eventId)).toEqual(['just-ended', 'past-new', 'past-old']);
  });

  it('puts every event in exactly one tab', () => {
    const entries = buildMyEvents([reg('a', event('x', 5)), reg('b', event('y', -50))], [sub('s', event('z', 7))]);
    const { upcoming, past } = splitMyEvents(entries, NOW);
    expect(upcoming.length + past.length).toBe(entries.length);
  });
});

describe('findMyEvent', () => {
  it('finds an entry by event id', () => {
    const entries = buildMyEvents([reg('a', event('x', 5))], []);
    expect(findMyEvent(entries, 'x')?.eventId).toBe('x');
    expect(findMyEvent(entries, 'nope')).toBeNull();
  });
});
