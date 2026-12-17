import { useEventStream } from '../../../hooks/useEventStream';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminEventPrepTab } from './AdminEventPrepTab';
import { AdminEventDetailPage } from '../../../pages/admin/AdminEventDetailPage';
import * as adminAuth from '../../admin/useSafeAuthUser';
import { clearCsrfToken, setCsrfToken } from '../../../lib/csrf';
import type {
  EventPrepChecklistResponse,
  EventView,
  PrepAssigneeOptionView,
  PrepTaskView,
  PrepTemplateDetailView,
  PrepTemplateSummaryView,
  UserView,
} from '../../../types/api';

vi.mock('../../../hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

const ASSIGNEE_ADMIN: PrepAssigneeOptionView = {
  user_id: 'u-admin',
  display_name: 'Alice Admin',
  role_label: 'admin',
};

const ASSIGNEE_CO: PrepAssigneeOptionView = {
  user_id: 'u-co',
  display_name: 'Lan Co-Organizer',
  role_label: 'co_organizer',
};

function makeTask(overrides: Partial<PrepTaskView> = {}): PrepTaskView {
  return {
    id: 'task-1',
    category: 'venue',
    title: 'Confirm room booking',
    notes: 'Coordinate security access at front desk.',
    status: 'todo',
    assignee: ASSIGNEE_ADMIN,
    due_at: '2026-08-08T09:00:00Z',
    is_overdue: false,
    display_order: 10,
    completed_at: null,
    completed_by_name: null,
    updated_at: '2026-08-01T00:00:00Z',
    ...overrides,
  };
}

function makeChecklistResponse(
  tasks: PrepTaskView[],
  appliedTemplateIds: string[] = [],
): EventPrepChecklistResponse {
  const doneCount = tasks.filter((t) => t.status === 'done').length;
  const skippedCount = tasks.filter((t) => t.status === 'skipped').length;
  const todoCount = tasks.filter((t) => t.status === 'todo').length;
  const inProgressCount = tasks.filter((t) => t.status === 'in_progress').length;
  const overdueCount = tasks.filter((t) => t.is_overdue).length;
  const actionable = tasks.length - skippedCount;
  return {
    event_id: 'ev-1',
    summary: {
      total_tasks: tasks.length,
      actionable_tasks: actionable,
      todo_count: todoCount,
      in_progress_count: inProgressCount,
      done_count: doneCount,
      skipped_count: skippedCount,
      overdue_count: overdueCount,
      completion_pct: actionable === 0 ? 0 : Math.floor((doneCount * 100) / actionable),
      applied_template_ids: appliedTemplateIds,
    },
    tasks,
    eligible_assignees: [ASSIGNEE_ADMIN, ASSIGNEE_CO],
  };
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'AWS Community Meetup Saigon',
    description: 'Technical meetup event.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2026-08-20T09:00:00Z',
    ends_at: '2026-08-20T12:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Bitexco Hall',
      venue_address: 'District 1, HCMC',
      online_url: null,
    },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-07-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: false,
    qa_require_check_in: false,
    networking_directory_enabled: false,
    live_engagement_enabled: true,
    intake_questions: [],
    created_at: '2026-07-01T00:00:00Z',
    updated_at: '2026-07-01T00:00:00Z',
    viewer: null,
    ...overrides,
  };
}

describe('AdminEventPrepTab', () => {
  beforeEach(() => {
    setCsrfToken('csrf-prep');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('renders native progress bar, overdue indicators, filters, and applies template without inline styles', async () => {
    const overdueDate = new Date(Date.now() - 2 * 86_400_000 - 3_600_000).toISOString();
    const t1 = makeTask({
      id: 't-1',
      category: 'venue',
      title: 'Confirm venue access',
      status: 'todo',
      assignee: ASSIGNEE_ADMIN,
      due_at: overdueDate,
      is_overdue: true,
    });
    const t2 = makeTask({
      id: 't-2',
      category: 'av_tech',
      title: 'Test HDMI projector',
      status: 'done',
      assignee: ASSIGNEE_CO,
      due_at: null,
      completed_at: '2026-08-05T09:00:00Z',
      completed_by_name: 'Lan Co-Organizer',
    });
    const t3 = makeTask({
      id: 't-3',
      category: 'post_event',
      title: 'Publish photo recap',
      status: 'skipped',
      assignee: null,
      due_at: null,
    });

    const checklistState = makeChecklistResponse([t1, t2, t3], ['tpl-std']);

    const tplSummary: PrepTemplateSummaryView = {
      id: 'tpl-std',
      name: 'Standard In-Person AWS Meetup',
      slug: 'standard-in-person-aws-meetup',
      description: 'Default organizer playbook',
      is_archived: false,
      item_count: 1,
      updated_at: '2026-07-01T00:00:00Z',
    };
    const tplDetail: PrepTemplateDetailView = {
      ...tplSummary,
      created_at: '2026-07-01T00:00:00Z',
      items: [
        {
          id: 'item-1',
          category: 'venue',
          title: 'Book backup room',
          notes: null,
          due_offset_days: -7,
          display_order: 10,
        },
      ],
    };

    const onSummaryChange = vi.fn();

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks') && method === 'GET') {
        return jsonResponse(checklistState);
      }
      if (url.endsWith('/api/v1/admin/prep-templates') && method === 'GET') {
        return jsonResponse({ templates: [tplSummary] });
      }
      if (url.endsWith('/api/v1/admin/prep-templates/tpl-std') && method === 'GET') {
        return jsonResponse(tplDetail);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventPrepTab
          eventId="ev-1"
          eventStartsAt="2026-08-20T09:00:00Z"
          eventTimezone="Asia/Ho_Chi_Minh"
          eventStatus="published"
          currentUserId="u-admin"
          canManageTemplates
          onSummaryChange={onSummaryChange}
        />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Confirm venue access')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // Native <progress> excludes skipped task: 1 done of 2 actionable (50%)
    const progress = screen.getByRole('progressbar', { name: /Event prep completion/i });
    expect(progress.tagName).toBe('PROGRESS');
    expect(progress).toHaveAttribute('value', '1');
    expect(progress).toHaveAttribute('max', '2');
    expect(progress).toHaveAttribute('data-complete', 'false');
    expect(screen.getByText(/1 of 2 done \(50%\) · 1 skipped/i)).toBeInTheDocument();
    expect(screen.getByText('1 overdue')).toBeInTheDocument();
    expect(screen.getByText('Overdue 2d')).toBeInTheDocument();
    expect(onSummaryChange).toHaveBeenCalledWith(checklistState.summary);

    // Filter by category button
    fireEvent.click(screen.getByRole('button', { name: /AV & Tech \(1\)/i }));
    expect(screen.queryByText('Confirm venue access')).not.toBeInTheDocument();
    expect(screen.getByText('Test HDMI projector')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /All categories \(3\)/i }));
    expect(screen.getByText('Confirm venue access')).toBeInTheDocument();

    // Filter by overdue status
    fireEvent.change(screen.getByLabelText(/^Status$/i), { target: { value: 'overdue' } });
    expect(screen.getByText('Confirm venue access')).toBeInTheDocument();
    expect(screen.queryByText('Test HDMI projector')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /AV & Tech \(1\)/i }));
    expect(screen.getByText('No matching prep tasks')).toBeVisible();
    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(screen.getByText('Test HDMI projector')).toBeVisible();

    // Test assignee filter ("mine")
    fireEvent.change(screen.getByLabelText(/^Assignee$/i), { target: { value: 'mine' } });
    expect(screen.getByText('Confirm venue access')).toBeInTheDocument();
    expect(screen.queryByText('Test HDMI projector')).not.toBeInTheDocument();
    expect(screen.queryByText('Publish photo recap')).not.toBeInTheDocument();
  });

  it('supports applying a template, adding tasks, inline updates, and keyboard reorder', async () => {
    let tasks: PrepTaskView[] = [];
    const tplSummary: PrepTemplateSummaryView = {
      id: 'tpl-std',
      name: 'Standard In-Person AWS Meetup',
      slug: 'standard-in-person-aws-meetup',
      description: 'Default meetup prep template',
      is_archived: false,
      item_count: 2,
      updated_at: '2026-07-01T00:00:00Z',
    };
    const tplDetail: PrepTemplateDetailView = {
      ...tplSummary,
      created_at: '2026-07-01T00:00:00Z',
      items: [
        {
          id: 'it-1',
          category: 'venue',
          title: 'Confirm room booking',
          notes: null,
          due_offset_days: -14,
          display_order: 10,
        },
        {
          id: 'it-2',
          category: 'speakers',
          title: 'Collect speaker slides',
          notes: null,
          due_offset_days: -3,
          display_order: 20,
        },
      ],
    };

    let reorderBody: unknown = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks') && method === 'GET') {
        return jsonResponse(makeChecklistResponse(tasks));
      }
      if (url.endsWith('/api/v1/admin/prep-templates') && method === 'GET') {
        return jsonResponse({ templates: [tplSummary] });
      }
      if (url.endsWith('/api/v1/admin/prep-templates/tpl-std') && method === 'GET') {
        return jsonResponse(tplDetail);
      }
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks/apply-template') && method === 'POST') {
        tasks = [
          makeTask({ id: 't-a', category: 'venue', title: 'Confirm room booking', display_order: 10 }),
          makeTask({
            id: 't-b',
            category: 'speakers',
            title: 'Collect speaker slides',
            display_order: 20,
            assignee: null,
          }),
        ];
        return jsonResponse(makeChecklistResponse(tasks, ['tpl-std']), 201);
      }
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks') && method === 'POST') {
        const payload = JSON.parse(String(init?.body)) as { category: PrepTaskView['category']; title: string };
        const created = makeTask({
          id: 't-custom',
          category: payload.category,
          title: payload.title,
          display_order: 30,
          assignee: null,
        });
        tasks = [...tasks, created];
        return jsonResponse(created, 201);
      }
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks/t-a') && method === 'PATCH') {
        const patch = JSON.parse(String(init?.body)) as Partial<PrepTaskView>;
        tasks = tasks.map((t) =>
          t.id === 't-a'
            ? {
                ...t,
                ...patch,
                completed_at: patch.status === 'done' ? '2026-08-10T00:00:00Z' : null,
              }
            : t,
        );
        return jsonResponse(tasks.find((t) => t.id === 't-a'));
      }
      if (url.endsWith('/api/v1/admin/events/ev-1/prep-tasks/order') && method === 'PUT') {
        reorderBody = JSON.parse(String(init?.body));
        tasks = [tasks[1], tasks[0], tasks[2]];
        return jsonResponse(makeChecklistResponse(tasks, ['tpl-std']));
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter>
        <AdminEventPrepTab
          eventId="ev-1"
          eventStartsAt="2026-08-20T09:00:00Z"
          eventTimezone="Asia/Ho_Chi_Minh"
          eventStatus="published"
          currentUserId="u-admin"
          canManageTemplates
        />
      </MemoryRouter>,
    );

    const applyTemplate = await screen.findByRole('button', { name: /Apply Standard AWS Meetup Template/i });
    expect(screen.getByRole('button', { name: 'Add custom task' })).toBeVisible();
    expect(screen.getByRole('link', { name: 'Manage templates' })).toHaveAttribute('href', '/admin/events/prep-templates');
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.queryByText('0/0')).not.toBeInTheDocument();
    fireEvent.click(applyTemplate);
    const applyDialog = await screen.findByRole('dialog');
    expect(await within(applyDialog).findByText('Collect speaker slides')).toBeInTheDocument();
    fireEvent.click(within(applyDialog).getByRole('button', { name: /Apply template/i }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(await screen.findByText('Confirm room booking')).toBeInTheDocument();
    expect(screen.getByText('Collect speaker slides')).toBeInTheDocument();

    // Add custom task via modal
    fireEvent.click(screen.getByRole('button', { name: /^Add task$/i }));
    const addDialog = await screen.findByRole('dialog');
    fireEvent.change(within(addDialog).getByLabelText(/Task title/i), {
      target: { value: 'Bring backup USB-C dongle' },
    });
    fireEvent.click(within(addDialog).getByRole('button', { name: /^Add task$/i }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(await screen.findByText('Bring backup USB-C dongle')).toBeInTheDocument();

    // Inline status update
    fireEvent.change(screen.getByLabelText('Status for Confirm room booking'), {
      target: { value: 'done' },
    });
    await waitFor(() =>
      expect(screen.getByText(/1 of 3 done \(33%\)/i)).toBeInTheDocument(),
    );

    // Switch to flat checklist order and move second task up
    fireEvent.change(screen.getByLabelText(/Layout & ordering/i), {
      target: { value: 'order' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Move Collect speaker slides up' }));
    await waitFor(() => expect(reorderBody).toEqual({ task_ids: ['t-b', 't-a', 't-custom'] }));
  });

  it.each([
    { canManageTemplates: true, eventStatus: 'published' as const },
    { canManageTemplates: false, eventStatus: 'published' as const },
    { canManageTemplates: true, eventStatus: 'cancelled' as const },
    { canManageTemplates: false, eventStatus: 'cancelled' as const },
  ])('keeps empty checklist actions matched to template permissions and event status (%o)', async ({
    canManageTemplates, eventStatus,
  }) => {
    vi.spyOn(globalThis, 'fetch').mockImplementationOnce(() => jsonResponse(makeChecklistResponse([])));
    render(
      <MemoryRouter>
        <AdminEventPrepTab
          eventId="ev-1"
          eventStartsAt="2026-08-20T09:00:00Z"
          eventTimezone="Asia/Ho_Chi_Minh"
          eventStatus={eventStatus}
          canManageTemplates={canManageTemplates}
        />
      </MemoryRouter>,
    );
    expect(await screen.findByRole('heading', {
      name: 'Internal Event Prep Checklist',
      level: 2,
    })).toBeVisible();
    expect(screen.getByText('No prep tasks yet')).toBeVisible();
    const manageLink = screen.queryByRole('link', { name: 'Manage templates' });
    const applyButton = screen.queryByRole('button', { name: 'Apply Standard AWS Meetup Template' });
    const addButton = screen.queryByRole('button', { name: 'Add custom task' });
    if (canManageTemplates) {
      expect(manageLink).toHaveAttribute('href', '/admin/events/prep-templates');
    } else {
      expect(manageLink).not.toBeInTheDocument();
    }
    if (eventStatus === 'published') {
      expect(applyButton).toBeVisible();
      expect(addButton).toBeVisible();
    } else {
      expect(applyButton).not.toBeInTheDocument();
      expect(addButton).not.toBeInTheDocument();
    }
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
  });

  it.each(['POST', 'PATCH'] as const)(
    'keeps the newer SSE snapshot when the %s response arrives last',
    async (method) => {
      const creating = method === 'POST';
      const original = makeTask();
      const written = creating
        ? makeTask({ id: 'task-2', title: 'Set up the projector' })
        : { ...original, status: 'done' as const };
      const newer = {
        ...written,
        title: creating ? 'Set up the backup projector' : 'Confirm the new room booking',
        status: creating ? 'done' as const : 'in_progress' as const,
        updated_at: '2026-08-02T00:00:00Z',
      };
      const latest = makeChecklistResponse(creating ? [original, newer] : [newer]);
      const refreshes: Array<(response: Response) => void> = [];
      const writes: Array<(response: Response) => void> = [];
      const onSummaryChange = vi.fn();
      let loaded = false;
      vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
        if (init?.method === method) {
          return new Promise<Response>((resolve) => writes.push(resolve));
        }
        if (loaded) return new Promise<Response>((resolve) => refreshes.push(resolve));
        loaded = true;
        return Response.json(makeChecklistResponse([original]));
      });
      render(
        <MemoryRouter>
          <AdminEventPrepTab
            eventId="ev-1"
            eventStartsAt="2026-08-20T09:00:00Z"
            eventStatus="published"
            onSummaryChange={onSummaryChange}
          />
        </MemoryRouter>,
      );

      const markDone = await screen.findByRole('checkbox', { name: "Mark 'Confirm room booking' as done" });
      if (creating) {
        fireEvent.click(screen.getByRole('button', { name: 'Add task' }));
        const dialog = await screen.findByRole('dialog');
        fireEvent.change(within(dialog).getByLabelText(/Task title/i), {
          target: { value: written.title },
        });
        fireEvent.click(within(dialog).getByRole('button', { name: 'Add task' }));
      } else {
        fireEvent.click(markDone);
      }
      await waitFor(() => expect(writes).toHaveLength(1));

      const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
        options.topics.includes('event:ev-1:prep')).pop()![0];
      await act(async () => stream.onEvent?.([]));
      expect(refreshes).toHaveLength(1);
      await act(async () => refreshes[0](Response.json(latest)));
      expect(screen.getByLabelText('Status for ' + newer.title)).toHaveValue(newer.status);
      expect(onSummaryChange).toHaveBeenLastCalledWith(latest.summary);

      await act(async () => writes[0](Response.json(written, creating ? { status: 201 } : undefined)));
      expect(onSummaryChange).toHaveBeenLastCalledWith(latest.summary);
      expect(screen.queryByText(written.title)).not.toBeInTheDocument();
      expect(screen.getAllByText(newer.title)).toHaveLength(1);
      expect(screen.getByLabelText('Status for ' + newer.title)).toHaveValue(newer.status);
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

      expect(refreshes).toHaveLength(2);
      await act(async () => refreshes[1](Response.json(latest)));
      expect(onSummaryChange).toHaveBeenLastCalledWith(latest.summary);
    },
  );

  it('controls "Prep checklist" tab visibility by role on AdminEventDetailPage', async () => {
    const mockUseUser = vi.spyOn(adminAuth, 'useSafeAuthUser');

    const mockFetchForEvent = (ev: EventView) =>
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url.endsWith(`/api/v1/admin/events/${ev.id}`) || url.endsWith(`/api/v1/events/${ev.id}`)) {
          return jsonResponse(ev);
        }
        if (url.endsWith(`/api/v1/admin/events/${ev.id}/prep-tasks`)) {
          return jsonResponse(
            makeChecklistResponse([makeTask({ is_overdue: true })]),
          );
        }
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      });

    // 1) Assigned check_in_staff must NOT see Prep checklist tab
    mockUseUser.mockReturnValue({ id: 'u-ci', role: 'member' } as unknown as UserView);
    mockFetchForEvent(makeEvent({ viewer: { registered: false, applied: false, registration_id: null, registration_status: null, staff_role: 'check_in_staff' } as unknown as EventView['viewer'] }));

    const firstRender = render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('tab', { name: /Attendees/i })).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: /Prep checklist/i })).not.toBeInTheDocument();
    firstRender.unmount();

    // 2) Assigned co_organizer sees Prep checklist tab and loads prep checklist cleanly
    vi.restoreAllMocks();
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ id: 'u-co', role: 'member' } as unknown as UserView);
    mockFetchForEvent(makeEvent({ viewer: { registered: false, applied: false, registration_id: null, registration_status: null, staff_role: 'co_organizer' } as unknown as EventView['viewer'] }));

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const prepTab = await screen.findByRole('tab', { name: /Prep checklist/i });
    fireEvent.click(prepTab);
    expect(await screen.findByText('Internal Event Prep Checklist')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Manage templates/i })).not.toBeInTheDocument();
  });
});

it('keeps a completed task and summary when a delayed prep refresh returns older data', async () => {
  setCsrfToken('csrf-prep');
  const task = makeTask();
  const otherTask = makeTask({ id: 'task-2', title: 'Confirm catering' });
  const staleChecklist = makeChecklistResponse([task, otherTask]);
  const replies: Array<(response: Response) => void> = [];
  const onSummaryChange = vi.fn();
  let loaded = false;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
    if (init?.method === 'PATCH') return Response.json({ ...task, status: 'done' });
    if (loaded) return new Promise<Response>((resolve) => replies.push(resolve));
    loaded = true;
    return Response.json(staleChecklist);
  });
  render(
    <MemoryRouter>
      <AdminEventPrepTab
        eventId="ev-1"
        eventStartsAt="2026-08-20T09:00:00Z"
        eventStatus="published"
        onSummaryChange={onSummaryChange}
      />
    </MemoryRouter>,
  );
  const markDone = await screen.findByRole('checkbox', { name: "Mark 'Confirm room booking' as done" });
  const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
    options.topics.includes('event:ev-1:prep')).pop()![0];
  await act(async () => stream.onResync?.({ reason: 'reconnected' }));
  expect(replies).toHaveLength(1);
  fireEvent.click(markDone);
  expect(await screen.findByRole('checkbox', { name: "Mark 'Confirm room booking' as to do" })).toBeChecked();
  await act(async () => replies[0](Response.json(staleChecklist)));
  expect(screen.getByRole('progressbar', { name: 'Event prep completion' })).toHaveAttribute('value', '1');
  expect(onSummaryChange).toHaveBeenLastCalledWith(expect.objectContaining({ done_count: 1 }));

  expect(replies).toHaveLength(2);
  const changedOtherTask = { ...otherTask, title: 'Confirm updated catering' };
  const reconciled = makeChecklistResponse([{ ...task, status: 'done' }, changedOtherTask]);
  await act(async () => replies[1](Response.json(reconciled)));
  expect(screen.getByText(changedOtherTask.title)).toBeVisible();
  expect(onSummaryChange).toHaveBeenLastCalledWith(reconciled.summary);

  await act(async () => stream.onEvent?.([]));
  await act(async () => stream.onResync?.({ reason: 'reconnected' }));
  expect(replies).toHaveLength(4);
  const latest = makeChecklistResponse([
    { ...task, status: 'done', title: 'Newest prep task' },
    changedOtherTask,
  ]);
  await act(async () => replies[3](Response.json(latest)));
  await act(async () => replies[2](Response.json(staleChecklist)));
  expect(screen.getByText('Newest prep task')).toBeVisible();
  expect(onSummaryChange).toHaveBeenLastCalledWith(latest.summary);
});
