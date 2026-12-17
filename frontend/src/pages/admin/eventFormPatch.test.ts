import { describe, expect, it } from 'vitest';
import type { AdminEventView } from '../../types/api';
import { changedEventFields, savedEventPayload } from './eventFormPatch';

const saved = {
  id: 'ev-1',
  title: 'Cloud day',
  description: 'About',
  status: 'published',
  starts_at: '2027-12-11T02:00:00Z',
  ends_at: '2027-12-11T10:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'hybrid', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: 'https://meet.example.com/a' },
  capacity: 120,
  venue_capacity_limit: 150,
  registration_opens_at: null,
  registration_closes_at: '2027-12-10T10:00:00Z',
  selection_criteria_note: null,
  speaker_application_window: { enabled: true, closes_at: '2027-12-05T10:00:00Z', is_open: true },
  speaker_materials_closes_at: '2027-12-10T00:00:00Z',
  max_speakers: 6,
  series: null,
  topic_tags: ['aws'],
  qa_enabled: true,
  qa_require_check_in: true,
  networking_directory_enabled: true,
  live_engagement_enabled: true,
  rsvp_reconfirmation_enabled: true,
  rsvp_reconfirmation_lead_hours: 48,
  rsvp_reconfirmation_auto_release_enabled: false,
  rsvp_reconfirmation_deadline_hours: null,
} as unknown as AdminEventView;

describe('changedEventFields', () => {
  it('sends nothing for an untouched form', () => {
    expect(changedEventFields(savedEventPayload(saved), saved)).toEqual({});
  });

  it('sends only the switch that changed, so other settings saved elsewhere survive', () => {
    const payload = { ...savedEventPayload(saved), qa_enabled: false };
    expect(changedEventFields(payload, saved)).toEqual({ qa_enabled: false });
  });

  it('sends a multi-field change with the zone for schedule fields', () => {
    const payload = {
      ...savedEventPayload(saved),
      ends_at: '2027-12-11T11:00:00Z',
      live_engagement_enabled: false,
    };
    expect(changedEventFields(payload, saved)).toEqual({
      ends_at: '2027-12-11T11:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
      live_engagement_enabled: false,
    });
  });

  it('compares values, not key order', () => {
    const payload = {
      ...savedEventPayload(saved),
      location: { online_url: 'https://meet.example.com/a', venue_address: 'Da Nang', venue_name: 'Hall A', type: 'hybrid' as const },
    };
    expect(changedEventFields(payload, saved)).toEqual({});
  });

  it('sends a new time zone with the start and end it was reviewed with', () => {
    const payload = { ...savedEventPayload(saved), timezone: 'Asia/Tokyo' };
    expect(changedEventFields(payload, saved)).toEqual({
      timezone: 'Asia/Tokyo',
      starts_at: '2027-12-11T02:00:00Z',
      ends_at: '2027-12-11T10:00:00Z',
    });
  });

  it('leaves omitted settings alone and keeps the explicit venue limit decision', () => {
    const { speaker_application_closes_at: _closes, max_speakers: _max, ...withoutSpeakerSettings } = savedEventPayload(saved);
    void _closes;
    void _max;
    const payload = { ...withoutSpeakerSettings, speaker_applications_enabled: false, venue_capacity_limit: null };
    expect(changedEventFields(payload, saved)).toEqual({ speaker_applications_enabled: false, venue_capacity_limit: null });
  });
});
