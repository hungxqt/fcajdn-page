import { describe, expect, it } from 'vitest';
import { featuredAction } from '../featuredAction';

const open = { status: 'published' as const, registration_window: { closes_at: null, is_open: true } };
const closed = { status: 'published' as const, registration_window: { closes_at: null, is_open: false } };

describe('featuredAction', () => {
  it('offers Register now only for a published event with an open window and no application', () => {
    expect(featuredAction(open)).toEqual({ label: 'Register now', isRegister: true });
    expect(featuredAction(open, null)).toEqual({ label: 'Register now', isRegister: true });
    expect(featuredAction(open, { participation: null, attendee_participation: null, speaker_participation: null }).isRegister).toBe(true);
  });

  it('never offers Register now when applications are closed', () => {
    expect(featuredAction(closed)).toEqual({ label: 'View event', isRegister: false });
    expect(featuredAction({ status: 'published' }).isRegister).toBe(false);
  });

  it('never offers Register now for events that are not published', () => {
    for (const status of ['draft', 'cancelled', 'completed'] as const) {
      expect(featuredAction({ ...open, status }).label).toBe('View event');
    }
  });

  it('shows where an existing application stands instead of Register now', () => {
    const attendee = (status: string) => ({ participation: null, attendee_participation: { type: 'attendee' as const, status, registration_id: 'r1', submission_id: null } });
    expect(featuredAction(open, attendee('registered')).label).toBe('View ticket');
    expect(featuredAction(open, attendee('pending')).label).toBe('View registration');
    expect(featuredAction(open, attendee('revoked'))).toEqual({ label: 'View event', isRegister: false });
    expect(featuredAction(open, attendee('rejected'))).toEqual({ label: 'Register now', isRegister: true });
    expect(featuredAction(closed, attendee('registered')).label).toBe('View ticket');
  });

  it('treats an approved speaker as ticketed but lets a pending proposal register to attend', () => {
    const speaker = (status: string) => ({ participation: null, speaker_participation: { type: 'speaker' as const, status, registration_id: null, submission_id: 's1' } });
    expect(featuredAction(open, speaker('approved')).label).toBe('View ticket');
    expect(featuredAction(open, speaker('pending')).isRegister).toBe(true);
  });

  it('reads the legacy single participation field too', () => {
    const legacy = { participation: { type: 'attendee' as const, status: 'registered', registration_id: 'r1', submission_id: null } };
    expect(featuredAction(open, legacy).label).toBe('View ticket');
  });
});
