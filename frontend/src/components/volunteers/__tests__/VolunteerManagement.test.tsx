import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../../context/AuthContext';
import { AdminEventVolunteersTab } from '../../admin/volunteers/AdminEventVolunteersTab';
import { EmailNotificationSettings } from '../../account/EmailNotificationSettings';
import { EventVolunteerSection } from '../EventVolunteerSection';
import { MyVolunteerAssignmentsSection } from '../MyVolunteerAssignmentsSection';
import { UnsubscribePage } from '../../../pages/public/UnsubscribePage';
import { clearCsrfToken, setCsrfToken } from '../../../lib/csrf';
import { emailNotificationTypeLabel } from '../../../lib/format';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { ApiError } from '../../../lib/api';
import type {
  AdminVolunteerAssignmentView,
  AdminVolunteerRoleView,
  MyVolunteerAssignmentView,
  VolunteerAssignmentView,
  VolunteerRoleView,
} from '../../../types/api';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

const sampleRole: VolunteerRoleView = {
  id: 'role-1',
  event_id: 'ev-1',
  title: 'Registration Desk',
  description: 'Welcome attendees and check badges at Gate A.',
  capacity: 4,
  approved_count: 1,
  remaining_slots: 3,
  status: 'open',
  display_order: 1,
  created_at: '2026-12-01T00:00:00Z',
  updated_at: '2026-12-01T00:00:00Z',
};

const adminRole: AdminVolunteerRoleView = {
  ...sampleRole,
  pending_count: 1,
  completed_count: 0,
};

const pendingAssignment: AdminVolunteerAssignmentView = {
  id: 'va-1',
  event_id: 'ev-1',
  role_id: 'role-1',
  role_title: 'Registration Desk',
  applicant: {
    id: 'user-vol-1',
    name: 'Tran Minh Khoa',
    avatar_url: null,
    job_title: 'Cloud Engineer',
    company_name: 'VietCloud',
  },
  status: 'pending',
  motivation: 'Happy to arrive 45m early to help guests.',
  briefing_note: null,
  reviewed_at: null,
  confirmed_at: null,
  withdrawn_at: null,
  created_at: '2026-12-02T03:00:00Z',
  updated_at: '2026-12-02T03:00:00Z',
};

const selfPendingAssignment: AdminVolunteerAssignmentView = {
  ...pendingAssignment,
  id: 'va-self',
  applicant: {
    id: 'org-1',
    name: 'Co Organizer Self',
    avatar_url: null,
    job_title: 'Organizer',
    company_name: null,
  },
};

describe('P4-F04 Volunteer Management UI', () => {
  beforeEach(() => {
    setCsrfToken('csrf-test');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('shows sign-in CTA for signed-out guests and supports member volunteer application & pre-start withdrawal under strict CSP', async () => {
    const rolesState: VolunteerRoleView[] = [sampleRole];
    let assignmentState: VolunteerAssignmentView | null = null;
    const postedBodies: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/events/ev-1/volunteer-roles' && method === 'GET') {
        return jsonResponse({ roles: rolesState, my_assignment: assignmentState });
      }
      if (url === '/api/v1/events/ev-1/volunteer-applications' && method === 'POST') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        postedBodies.push(body);
        assignmentState = {
          id: 'va-new',
          event_id: 'ev-1',
          role_id: 'role-1',
          role_title: 'Registration Desk',
          status: 'pending',
          motivation: String(body.motivation ?? ''),
          briefing_note: null,
          reviewed_at: null,
          confirmed_at: null,
          withdrawn_at: null,
          created_at: '2026-12-03T01:00:00Z',
          updated_at: '2026-12-03T01:00:00Z',
        };
        return jsonResponse(assignmentState, 201);
      }
      if (url === '/api/v1/events/ev-1/volunteer-assignments/me' && method === 'DELETE') {
        assignmentState = {
          ...assignmentState!,
          status: 'withdrawn',
          withdrawn_at: '2026-12-03T02:00:00Z',
        };
        return jsonResponse(assignmentState);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    // 1. Signed-out view shows Sign in link
    const guestRender = render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <EventVolunteerSection
          eventId="ev-1"
          eventStatus="published"
          eventStartsAt="2028-06-15T02:00:00Z"
          locationPathWithSearch="/events/ev-1"
          isAuthenticated={false}
        />
      </MemoryRouter>,
    );

    const signInLink = await screen.findByRole('link', { name: 'Sign in to volunteer' });
    expect(signInLink).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    expect(guestRender.container.querySelector('[style]')).toBeNull();
    cleanup();

    // 2. Signed-in member applies and withdraws before event start
    const memberRender = render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <EventVolunteerSection
          eventId="ev-1"
          eventStatus="published"
          eventStartsAt="2028-06-15T02:00:00Z"
          locationPathWithSearch="/events/ev-1"
          isAuthenticated
        />
      </MemoryRouter>,
    );

    const applyBtn = await screen.findByRole('button', { name: 'Volunteer for Registration Desk' });
    fireEvent.click(applyBtn);

    const dialog = document.querySelector('dialog[open]');
    expect(dialog).not.toBeNull();
    fireEvent.change(
      await screen.findByLabelText(/Why would you like to help with this role/i),
      { target: { value: 'I have helped at 3 previous AWS Community Days.' } },
    );
    fireEvent.click(screen.getByRole('button', { name: 'Submit volunteer application' }));

    await waitFor(() => {
      expect(postedBodies).toHaveLength(1);
    });
    expect(postedBodies[0]).toEqual({
      role_id: 'role-1',
      motivation: 'I have helped at 3 previous AWS Community Days.',
    });
    expect(await screen.findByText('Pending review')).toBeInTheDocument();

    // Withdraw via ConfirmDialog
    fireEvent.click(screen.getByRole('button', { name: /Withdraw volunteer application/i }));
    const confirmBtn = await screen.findByRole('button', { name: 'Withdraw application' });
    fireEvent.click(confirmBtn);

    expect(await screen.findByText('Your volunteer assignment was withdrawn.')).toBeInTheDocument();
    expect(memberRender.container.querySelector('[style]')).toBeNull();
    expect(rolesState).toHaveLength(1);
  });

  it('renders approved briefing notes and withdrawal on MyVolunteerAssignmentsSection', async () => {
    const myItems: MyVolunteerAssignmentView[] = [
      {
        id: 'va-approved',
        event: {
          id: 'ev-2',
          title: 'AWS Serverless Workshop',
          status: 'published',
          starts_at: '2028-07-01T02:00:00Z',
          ends_at: '2028-07-01T06:00:00Z',
        },
        role_id: 'role-2',
        role_title: 'Stage Mic Runner',
        status: 'approved',
        motivation: 'Ready to run Q&A mics.',
        briefing_note: 'Meet stage lead at backstage door 08:30 AM.',
        reviewed_at: '2026-12-03T05:00:00Z',
        confirmed_at: null,
        withdrawn_at: null,
        created_at: '2026-12-02T05:00:00Z',
        updated_at: '2026-12-03T05:00:00Z',
      },
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.startsWith('/api/v1/me/volunteer-assignments') && method === 'GET') {
        return jsonResponse({
          data: myItems,
          meta: { page: 1, page_size: 20, total_items: myItems.length, total_pages: 1 },
        });
      }
      if (url === '/api/v1/events/ev-2/volunteer-assignments/me' && method === 'DELETE') {
        myItems.splice(0, myItems.length, {
          ...myItems[0],
          status: 'withdrawn',
          withdrawn_at: '2026-12-04T00:00:00Z',
        });
        return jsonResponse({
          ...myItems[0],
          event_id: 'ev-2',
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter>
        <MyVolunteerAssignmentsSection nowMs={Date.parse('2027-01-01T00:00:00Z')} />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Stage Mic Runner')).toBeInTheDocument();
    expect(screen.getByText(/Meet stage lead at backstage door 08:30 AM\./)).toBeInTheDocument();
    expect(screen.getByText('Approved')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Withdraw volunteer application/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Withdraw' }));

    expect(
      await screen.findByText(/Withdrew volunteer application for "Stage Mic Runner"/),
    ).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('supports organizer role creation, review approval with briefing note, self-review block UI, and batch completion under strict CSP', async () => {
    let roles: AdminVolunteerRoleView[] = [adminRole];
    let assignments: AdminVolunteerAssignmentView[] = [pendingAssignment, selfPendingAssignment];
    const batchPayloads: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/admin/events/ev-1/volunteer-roles' && method === 'GET') {
        return jsonResponse({ data: roles });
      }
      if (url === '/api/v1/admin/events/ev-1/volunteer-roles' && method === 'POST') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        const created: AdminVolunteerRoleView = {
          id: 'role-2',
          event_id: 'ev-1',
          title: String(body.title),
          description: String(body.description ?? ''),
          capacity: Number(body.capacity ?? 1),
          approved_count: 0,
          remaining_slots: Number(body.capacity ?? 1),
          pending_count: 0,
          completed_count: 0,
          status: 'open',
          display_order: Number(body.display_order ?? 2),
          created_at: '2026-12-03T00:00:00Z',
          updated_at: '2026-12-03T00:00:00Z',
        };
        roles = [...roles, created];
        return jsonResponse(created, 201);
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/volunteer-assignments') && method === 'GET') {
        return jsonResponse({
          data: assignments,
          meta: { page: 1, page_size: 20, total_items: assignments.length, total_pages: 1 },
        });
      }
      if (url === '/api/v1/admin/events/ev-1/volunteer-assignments/va-1/review' && method === 'POST') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        assignments = assignments.map((a) =>
          a.id === 'va-1'
            ? {
                ...a,
                status: 'approved',
                briefing_note: typeof body.briefing_note === 'string' ? body.briefing_note : null,
                reviewed_at: '2026-12-03T09:00:00Z',
              }
            : a,
        );
        return jsonResponse(assignments[0]);
      }
      if (url === '/api/v1/admin/events/ev-1/volunteer-assignments/batch-complete' && method === 'POST') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        batchPayloads.push(body);
        assignments = assignments.map((a) =>
          a.id === 'va-1'
            ? { ...a, status: 'completed', confirmed_at: '2026-12-05T10:00:00Z' }
            : a,
        );
        return jsonResponse({ updated: [assignments[0]] });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <AdminEventVolunteersTab
        eventId="ev-1"
        eventStatus="published"
        eventStartsAt="2028-06-15T02:00:00Z"
        currentUserId="org-1"
      />,
    );

    expect(await screen.findByText('Tran Minh Khoa')).toBeInTheDocument();
    expect(
      screen.getByText('Self-review blocked (another organizer must review)'),
    ).toBeInTheDocument();
    expect(container.querySelector('.wave5-table.wave5-table-stacked')).not.toBeNull();

    // 1. Add a new role
    fireEvent.click(screen.getByRole('button', { name: 'Add volunteer role' }));
    fireEvent.change(await screen.findByLabelText(/Role title/i), {
      target: { value: 'Workshop Mentor Helper' },
    });
    fireEvent.change(screen.getByLabelText(/Slot capacity/i), {
      target: { value: '3' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Create volunteer role' }));
    expect(await screen.findByText('Created volunteer role "Workshop Mentor Helper".')).toBeInTheDocument();

    // 2. Approve Khoa with briefing note
    fireEvent.click(screen.getByRole('button', { name: 'Approve Tran Minh Khoa' }));
    fireEvent.change(
      await screen.findByLabelText(/Briefing note \/ shift instructions/i),
      { target: { value: 'Gate A badge station, 08:00 AM.' } },
    );
    fireEvent.click(screen.getByRole('button', { name: 'Confirm approval' }));
    expect(
      await screen.findByText('Approved Tran Minh Khoa for "Registration Desk".'),
    ).toBeInTheDocument();

    // 3. Batch mark Khoa completed
    const selectCheckbox = await screen.findByRole('checkbox', { name: 'Select Tran Minh Khoa' });
    fireEvent.click(selectCheckbox);
    fireEvent.click(screen.getByRole('button', { name: /Mark completed \(1\)/i }));

    await waitFor(() => {
      expect(batchPayloads).toHaveLength(1);
    });
    expect(batchPayloads[0]).toEqual({
      assignment_ids: ['va-1'],
      outcome: 'completed',
    });
    expect(
      await screen.findByText('Marked 1 volunteer shift(s) as completed.'),
    ).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('renders volunteer_updates preference toggle, unsubscribe label, and P4-F04 error/email labels', async () => {
    const putBodies: Array<Record<string, unknown>> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/auth/bootstrap') {
        return jsonResponse({}, 404);
      }
      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'u-pref-1',
          email: 'pref@example.test',
          name: 'Preference Member',
          role: 'user',
          status: 'active',
        });
      }
      if (url === '/api/v1/me/notification-preferences' && method === 'GET') {
        return jsonResponse({
          data: [
            { type: 'event_published', email_enabled: false, consented_at: null },
            { type: 'post_event_followup', email_enabled: true, consented_at: null },
            { type: 'volunteer_updates', email_enabled: true, consented_at: null },
          ],
        });
      }
      if (url === '/api/v1/me/notification-preferences' && method === 'PUT') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        putBodies.push(body);
        return jsonResponse({
          data: [
            { type: 'event_published', email_enabled: false, consented_at: null },
            { type: 'post_event_followup', email_enabled: true, consented_at: null },
            { type: 'volunteer_updates', email_enabled: false, consented_at: null },
          ],
        });
      }
      if (url === '/api/v1/notification-preferences/unsubscribe' && method === 'POST') {
        return jsonResponse({ type: 'volunteer_updates', email_enabled: false });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <AuthProvider>
        <MemoryRouter>
          <EmailNotificationSettings />
        </MemoryRouter>
      </AuthProvider>,
    );

    const volTitle = await screen.findByText('Volunteer role updates & reminders');
    const volRow = volTitle.parentElement?.parentElement as HTMLElement;
    expect(within(volRow).getByText(/24-hour volunteer shift reminders/)).toBeInTheDocument();
    const volToggle = within(volRow).getByRole('button', { name: 'Turn off' });
    fireEvent.click(volToggle);

    await waitFor(() => {
      expect(putBodies).toHaveLength(1);
    });
    expect(putBodies[0]).toEqual({
      preferences: [{ type: 'volunteer_updates', email_enabled: false }],
    });
    cleanup();

    render(
      <MemoryRouter initialEntries={['/unsubscribe?token=vol-tok-1']}>
        <Routes>
          <Route path="/unsubscribe" element={<UnsubscribePage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(
      await screen.findByText('volunteer shift updates & reminders'),
    ).toBeInTheDocument();

    expect(emailNotificationTypeLabel('volunteer_application_received')).toBe(
      'Volunteer application received',
    );
    expect(emailNotificationTypeLabel('volunteer_reminder')).toBe(
      'Volunteer shift reminder (24 hr)',
    );
    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 403,
          code: 'self_review_forbidden',
          description: 'Self review forbidden',
        }),
      ),
    ).toContain('cannot approve, decline, or complete your own volunteer assignment');
  });
});
