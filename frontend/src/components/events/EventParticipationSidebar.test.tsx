import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { eventTimeline } from '../../lib/eventLifecycle';
import { attendeeKind } from '../../lib/myEvents';
import type { EventView, RegistrationView, UserView, ViewerParticipationView } from '../../types/api';
import { EventParticipationSidebar } from './EventParticipationSidebar';

const event = {
  id: 'event-1',
  title: 'FCAJ Da Nang',
  status: 'published',
  starts_at: '2027-12-01T02:00:00Z',
  ends_at: '2027-12-01T06:00:00Z',
  registration_opens_at: null,
  registration_closes_at: null,
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'offline', venue_name: 'Hall', venue_address: 'Da Nang', online_url: null },
  speaker_application_window: { enabled: true, is_open: true },
  viewer: null,
} as unknown as EventView;
const user = { id: 'user-1' } as unknown as UserView;
/** Before the event, while registration is open. */
const timeline = eventTimeline(event, Date.parse('2027-11-20T00:00:00Z'));

function speaker(status: string): ViewerParticipationView {
  return {
    type: 'speaker',
    status: status as ViewerParticipationView['status'],
    effective_status: status,
    registration_id: null,
    submission_id: 'sub-1',
    participation_id: 'part-spk-1',
    checked_in: false,
    reconfirmation_status: null,
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    reconfirmation_open_at: null,
    reconfirmation_auto_release_deadline_at: null,
    can_reconfirm: false,
  };
}

function closedReg(closedReason: RegistrationView['closed_reason']): RegistrationView {
  return {
    id: 'reg-1',
    status: 'cancelled',
    effective_status: 'cancelled',
    applied_at: '2026-11-19T00:00:00Z',
    registered_at: null,
    cancelled_at: '2026-11-20T00:00:00Z',
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: closedReason,
    reconfirmation_status: 'not_requested',
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    rsvp_reconfirmation_enabled: true,
    reconfirmation_open_at: null,
    reconfirmation_auto_release_deadline_at: null,
    can_reconfirm: false,
    application: null,
    event: { id: 'event-1', title: 'FCAJ Da Nang', status: 'published', starts_at: event.starts_at, ends_at: event.ends_at },
  };
}

function renderSidebar(speakerParticipation: ViewerParticipationView | null, lastClosedReg: RegistrationView | null) {
  return render(
    <MemoryRouter>
      <EventParticipationSidebar
        event={event} user={user} locationPathWithSearch="/events/event-1" timeline={timeline} calendar={null}
        downloadingIcs={false} canCancel canAttend canSpeak={false} actionBusy={false}
        attendee={null} speaker={speakerParticipation} lastClosedReg={lastClosedReg}
        onDownloadIcs={vi.fn()} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
      />
    </MemoryRouter>,
  );
}

describe('EventParticipationSidebar speaker conversion', () => {
  it('hides attendee apply and the withdrawn alert for an approved speaker', () => {
    renderSidebar(speaker('approved'), closedReg('converted_to_speaker'));
    expect(screen.queryByRole('button', { name: 'Apply again' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Apply to attend' })).toBeNull();
    expect(screen.queryByText(/previous application was withdrawn/)).toBeNull();
    expect(screen.getByText('You are speaking at this event. Your speaker ticket replaces an attendee registration.')).toBeTruthy();
    expect(screen.getByRole('link', { name: 'View speaker ticket' })).toBeTruthy();
  });

  it('keeps attendee registration available while the speaker proposal is pending', () => {
    renderSidebar(speaker('pending'), null);
    expect(screen.getByRole('button', { name: 'Apply to attend' })).toBeTruthy();
    expect(screen.queryByText(/You are speaking at this event/)).toBeNull();
  });

  it('blocks cross-role attendee apply when speaker participation is restricted, and offers apply again when not restricted', () => {
    renderSidebar(speaker('revoked'), closedReg('converted_to_speaker'));
    expect(screen.queryByRole('button', { name: 'Apply to attend' })).toBeNull();
    expect(screen.getByText(/participation access for this event was revoked/i)).toBeTruthy();

    // When explicit restriction is false (e.g. legacy speaker revoke or lifted restriction), apply flow is restored.
    render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={{
            ...event,
            viewer: {
              participation: null,
              attendee_participation: null,
              speaker_participation: speaker('revoked'),
              co_speaker_participation: null,
              self_service_restricted: false,
              restriction: null,
              can_manage: false,
              staff_role: null,
            },
          }}
          user={user}
          locationPathWithSearch="/events/event-1"
          timeline={timeline} calendar={null}
          downloadingIcs={false}
          canCancel
          canAttend
          canSpeak={false}
          actionBusy={false}
          attendee={null}
          speaker={speaker('revoked')}
          lastClosedReg={closedReg('converted_to_speaker')}
          isRestricted={false}
          onDownloadIcs={vi.fn()}
          onOpenApplyModal={vi.fn()}
          onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('button', { name: 'Apply to attend' })).toBeTruthy();
  });

  it('keeps the withdrawn alert and Apply again for a user withdrawal', () => {
    renderSidebar(null, closedReg('withdrawn'));
    expect(screen.getByText('Your previous application was withdrawn. You can apply again.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Apply again' })).toBeTruthy();
  });
});

describe('EventParticipationSidebar ticket entry', () => {
  function renderWithAttendee(status: string, canAttend = false, canCancel = true, effectiveStatus = status) {
    const attendee: ViewerParticipationView = {
      type: 'attendee',
      status: status as ViewerParticipationView['status'],
      effective_status: effectiveStatus,
      participation_id: 'part-1',
      checked_in: false,
      registration_id: 'reg-1',
      submission_id: null,
      reconfirmation_status: 'not_requested',
      reconfirmation_requested_at: null,
      reconfirmation_responded_at: null,
      reconfirmation_open_at: null,
      reconfirmation_auto_release_deadline_at: null,
      can_reconfirm: false,
    };
    return render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={event} user={user} locationPathWithSearch="/events/event-1" timeline={timeline} calendar={null}
          downloadingIcs={false} canCancel={canCancel} canAttend={canAttend} canSpeak={false} actionBusy={false}
          attendee={attendeeKind(attendee)} speaker={null} lastClosedReg={null}
          onDownloadIcs={vi.fn()} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
  }

  it('shows View ticket linking to the event view for a registered attendee', () => {
    renderWithAttendee('registered');
    expect(screen.getByRole('link', { name: 'View ticket' }).getAttribute('href')).toBe('/me/events/event-1#ticket');
    expect(screen.queryByRole('link', { name: 'View attendee ticket' })).toBeNull();
  });

  it('hides Cancel registration when cancelling is not allowed (started or checked in)', () => {
    const view = renderWithAttendee('registered', false, true);
    expect(screen.getByRole('button', { name: 'Cancel registration' })).toBeTruthy();
    view.unmount();
    renderWithAttendee('registered', false, false);
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    expect(screen.getByRole('link', { name: 'View ticket' })).toBeTruthy();
  });

  it('sends a guest to /login with next set to the event page', () => {
    render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={event} user={null} locationPathWithSearch="/events/event-1?tab=x" timeline={timeline} calendar={null}
          downloadingIcs={false} canCancel canAttend canSpeak={false} actionBusy={false}
          attendee={null} speaker={null} lastClosedReg={null}
          onDownloadIcs={vi.fn()} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Apply to attend' }).getAttribute('href'))
      .toBe('/login?next=%2Fevents%2Fevent-1%3Ftab%3Dx');
  });

  it('shows no ticket link while the application is pending', () => {
    renderWithAttendee('pending');
    expect(screen.queryByRole('link', { name: /ticket/i })).toBeNull();
  });

  it('explains expiration and hides withdrawal for a raw pending application', () => {
    renderWithAttendee('pending', false, true, 'application_expired');
    expect(screen.getByText('Application expired')).toBeInTheDocument();
    expect(screen.getByText('The event started before your application was reviewed.')).toBeInTheDocument();
    expect(screen.queryByText(/waiting for/i)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Withdraw application' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'View ticket' })).not.toBeInTheDocument();
  });

  it('allows applying again after rejection when open, and blocks re-apply when revoked', () => {
    renderWithAttendee('rejected', true);
    expect(screen.getByText('Your previous application was not selected. You can apply again.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Apply again' })).toBeTruthy();

    renderWithAttendee('revoked', false);
    expect(screen.getByText('Revoked')).toBeTruthy();
    expect(screen.getByText('Your registration was revoked by an organizer. You cannot apply again for this event.')).toBeTruthy();
  });
});

describe('EventParticipationSidebar action hierarchy', () => {
  const cfpEvent = {
    ...event,
    speaker_application_window: { enabled: true, is_open: true, closes_at: '2027-11-25T10:00:00Z' },
  } as unknown as EventView;
  const cfpTimeline = eventTimeline(cfpEvent, Date.parse('2027-11-20T00:00:00Z'));

  it('orders register, speaker proposal and calendar from strongest to lightest', () => {
    const onDownloadIcs = vi.fn();
    render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={cfpEvent} timeline={cfpTimeline} user={user} locationPathWithSearch="/events/event-1"
          calendar="add" downloadingIcs={false} canCancel={false} canAttend canSpeak actionBusy={false}
          attendee={null} speaker={null} lastClosedReg={null}
          onDownloadIcs={onDownloadIcs} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
    const register = screen.getByRole('button', { name: 'Apply to attend' });
    const speakerLink = screen.getByRole('link', { name: 'Submit a speaker proposal' });
    const calendar = screen.getByRole('button', { name: /Add to calendar/ });
    expect(register).toHaveClass('bg-action-primary');
    expect(speakerLink).toHaveAttribute('href', '/events/event-1/apply');
    expect(speakerLink.className).not.toContain('bg-action-primary');
    expect(screen.getByText('Proposals close November 25, 2027 at 5:00 PM')).toBeInTheDocument();
    expect(calendar).toHaveAttribute('data-slot', 'calendar-action');
    // DOM order follows the visual hierarchy.
    expect(register.compareDocumentPosition(speakerLink) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(speakerLink.compareDocumentPosition(calendar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    calendar.click();
    expect(onDownloadIcs).toHaveBeenCalledTimes(1);
  });

  it('sends a guest to sign in before the speaker proposal form', () => {
    render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={cfpEvent} timeline={cfpTimeline} user={null} locationPathWithSearch="/events/event-1"
          calendar={null} downloadingIcs={false} canCancel={false} canAttend={false} canSpeak actionBusy={false}
          attendee={null} speaker={null} lastClosedReg={null}
          onDownloadIcs={vi.fn()} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Submit a speaker proposal' })).toHaveAttribute(
      'href',
      '/login?next=%2Fevents%2Fevent-1%2Fapply',
    );
    expect(screen.queryByRole('link', { name: 'Apply to attend' })).toBeNull();
    expect(screen.queryByRole('button', { name: /calendar/ })).toBeNull();
  });

  it('shows no registration or speaker action once the event is over', () => {
    const ended = eventTimeline(cfpEvent, Date.parse('2027-12-02T00:00:00Z'));
    render(
      <MemoryRouter>
        <EventParticipationSidebar
          event={cfpEvent} timeline={ended} user={user} locationPathWithSearch="/events/event-1"
          calendar={null} downloadingIcs={false} canCancel={false} canAttend={false} canSpeak={false} actionBusy={false}
          attendee={null} speaker={null} lastClosedReg={null}
          onDownloadIcs={vi.fn()} onOpenApplyModal={vi.fn()} onCancelAttendee={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { name: 'Event details' })).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.queryByRole('link', { name: /Register|speaker proposal/ })).toBeNull();
  });
});