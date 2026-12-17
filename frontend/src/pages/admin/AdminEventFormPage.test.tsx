import { useEventStream } from '../../hooks/useEventStream';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, Route, RouterProvider, Routes } from 'react-router-dom';
import { AdminEventFormPage } from './AdminEventFormPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { changeDateTime24, dateTime24Value } from '../../test/dateTime24';
import type { AdminEventView } from '../../types/api';

vi.mock('../../hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

const event: AdminEventView = {
  id: 'edit-event', title: 'Curated cloud day', description: 'Description', status: 'draft',
  selection_criteria_note: 'Hands-on cloud experience first',
  starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Main hall', venue_address: null, online_url: null },
  capacity: 80, registered_count: 0, seats_remaining: 80,
  registration_opens_at: '2026-12-10T02:00:00Z', registration_closes_at: '2026-12-16T02:00:00Z',
  registration_window: { opens_at: '2026-12-10T02:00:00Z', closes_at: '2026-12-16T02:00:00Z', is_open: false },
  speaker_application_window: { enabled: false, is_open: false, closes_at: null },
  speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
  banner_version: '0', banner: null,
  published_at: null, cancelled_at: null, cancellation_reason: null,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', viewer: null,
  venue_capacity_limit: 120, stale_pending_count: 0, pending_application_count: 0, finalized_at: null,
  rsvp_reconfirmation_enabled: true, rsvp_reconfirmation_lead_hours: 48,
  rsvp_reconfirmation_auto_release_enabled: false, rsvp_reconfirmation_deadline_hours: null,
  rsvp_reconfirmation_sent_at: null,
  has_recap: false, has_recording: false, recap_markdown: null, recording_url: null,
  series: null, topic_tags: [], qa_enabled: true, qa_require_check_in: false,
  networking_directory_enabled: true,
  live_engagement_enabled: true,
  intake_questions: [],
};

afterEach(() => { cleanup(); vi.restoreAllMocks(); clearCsrfToken(); });

describe('AdminEventFormPage edit mode', () => {
  it('loads the event from the admin endpoint and fills the form', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : event));
    render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    expect(await screen.findByLabelText(/Event name/)).toHaveValue('Curated cloud day');
    const target = screen.getByLabelText(/Target capacity/);
    expect(target).toHaveValue(80);
    expect(target).toHaveAccessibleDescription(/Registered 0 · Target must be at least 0/);
    const urls = fetchSpy.mock.calls.map(([input]) => String(input));
    expect(urls.some((url) => url.endsWith('/api/v1/admin/events/edit-event'))).toBe(true);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows the shared checkbox indicator when proposals are enabled', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : event));
    render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    const checkbox = await screen.findByRole('checkbox', { name: /Allow users to submit speaker proposals/ });
    expect(checkbox).not.toBeChecked();
    fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();
    expect(checkbox.querySelector('svg')).toBeInTheDocument();
  });

  it('gives the registration opening and deadline inputs distinct ids and labels', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      new Response(JSON.stringify(event), { status: 200, headers: { 'Content-Type': 'application/json' } }));
    const { container } = render(<MemoryRouter initialEntries={['/admin/events/edit-event/edit']}><Routes>
      <Route path="/admin/events/:eventId/edit" element={<AdminEventFormPage mode="edit" />} />
    </Routes></MemoryRouter>);
    const opens = await screen.findByLabelText(/Registration opens/);
    const closes = screen.getByLabelText(/Registration deadline/);
    expect(opens).not.toBe(closes);
    expect(opens.id).not.toBe(closes.id);
    const ids = Array.from(container.querySelectorAll('[id]')).map((node) => node.id);
    expect(ids.filter((id, index) => ids.indexOf(id) !== index)).toEqual([]);
  });
});

const emptyOptionalEvent: AdminEventView = {
  ...event,
  registration_opens_at: null,
  registration_closes_at: null,
  registration_window: { opens_at: null, closes_at: null, is_open: false },
};

function renderForm(mode: 'create' | 'edit') {
  const router = createMemoryRouter([
    { path: '/admin/events/new', element: <AdminEventFormPage mode="create" /> },
    { path: '/admin/events/:eventId/edit', element: <AdminEventFormPage mode="edit" /> },
    { path: '/admin/events', element: <h1>Events</h1> },
    { path: '/admin/events/:eventId', element: <h1>Event details</h1> },
  ], { initialEntries: [mode === 'create' ? '/admin/events/new' : '/admin/events/edit-event/edit'] });
  render(<RouterProvider router={router} />);
}

function section(title: string) {
  return screen.getByText(title, { selector: 'summary, summary span' }).closest('details')!;
}

it.each(['create', 'edit'] as const)('keeps optional fields compact and aligns the footer in %s mode', async (mode) => {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json(emptyOptionalEvent));
  renderForm(mode);
  expect(await screen.findByLabelText(/Event description/, { selector: 'textarea' })).toHaveAttribute('rows', '5');
  expect(screen.getByLabelText(/Selection criteria/)).toHaveAttribute('rows', '3');
  expect(section('Registration window')).not.toHaveAttribute('open');
  if (mode === 'create') {
    expect(screen.getByRole('heading', { name: 'Create event draft' })).toBeInTheDocument();
    expect(screen.getByText('Opens on publication · Closes at event start')).toBeVisible();
  }
  expect(section('Series & tags')).not.toHaveAttribute('open');
  expect(screen.queryByLabelText('Speaker proposal deadline')).not.toBeInTheDocument();
  expect(screen.getByLabelText(/Start time/)).toBeVisible();

  const cancel = screen.getByRole('link', { name: 'Cancel' });
  const save = screen.getByRole('button', { name: mode === 'create' ? 'Create event draft' : 'Save changes' });
  for (const action of [cancel, save]) {
    expect(action).toHaveAttribute('data-slot', 'button');
    expect(action).toHaveClass('h-control-lg');
  }
  expect(cancel.parentElement).toBe(save.parentElement);
  expect(cancel.parentElement).toHaveClass('grid', 'sm:flex');
});

it('opens populated sections when loading an existing event', async () => {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json({
    ...event,
    topic_tags: ['rust'],
    speaker_application_window: { enabled: true, is_open: false, closes_at: '2026-12-16T02:00:00Z' },
  }));
  renderForm('edit');

  expect(await screen.findByLabelText(/Registration opens/)).toHaveValue('2026-12-10');
  expect(section('Registration window')).toHaveAttribute('open');
  expect(section('Series & tags')).toHaveAttribute('open');
  expect(screen.getByLabelText(/Topic tags/)).toHaveValue('rust');
  expect(section('Speaker settings')).toHaveAttribute('open');
  expect(screen.getByLabelText('Speaker proposal deadline')).toHaveValue('2026-12-16');
});

it('reopens a collapsed registration window and focuses its invalid time', async () => {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json(event));
  renderForm('edit');
  const date = await screen.findByLabelText(/Registration opens/);
  const time = within(date.parentElement!).getByRole('textbox');
  fireEvent.change(time, { target: { value: '25:00' } });
  section('Registration window').open = false;
  fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));

  expect(await screen.findByText('Time is invalid or ambiguous in the selected time zone.')).toBeVisible();
  expect(section('Registration window')).toHaveAttribute('open');
  await waitFor(() => expect(time).toHaveFocus());
});

it('reopens both participation sections and focuses an invalid RSVP cutoff', async () => {
  const fetch = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json({
    ...event, rsvp_reconfirmation_enabled: true, rsvp_reconfirmation_lead_hours: 48,
  }));
  renderForm('edit');
  await screen.findByDisplayValue(event.title);
  const participation = section('Participation options');
  fireEvent.click(participation.querySelector('summary')!);
  const advanced = section('Opt-in auto-release (advanced, optional)');
  fireEvent.click(advanced.querySelector('summary')!);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Automatically release unconfirmed seats after deadline' }));
  const cutoff = screen.getByRole('spinbutton', { name: /Auto-release cutoff/ });
  fireEvent.change(cutoff, { target: { value: '45' } });
  advanced.open = false;
  participation.open = false;
  fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));

  expect(await screen.findByText(/cutoff must leave at least 12 hours/i)).toBeVisible();
  expect(participation.open && advanced.open).toBe(true);
  await waitFor(() => expect(cutoff).toHaveFocus());
  expect(fetch.mock.calls.some(([, init]) => init?.method === 'PATCH')).toBe(false);
});

it('opens a previously empty section and focuses the field named by the API error', async () => {
  setCsrfToken('test-csrf');
  const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) =>
    init?.method === 'PATCH'
      ? Response.json({
          code: 'validation_failed',
          message: 'Validation failed',
          errors: { series_id: [{ code: 'invalid' }] },
        }, { status: 422 })
      : Response.json(emptyOptionalEvent),
  );
  renderForm('edit');
  await screen.findByLabelText(/Event name/);
  expect(section('Series & tags')).not.toHaveAttribute('open');

  fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  const series = screen.getByLabelText(/Event series/);
  await waitFor(() => expect(series).toHaveFocus());
  expect(fetchSpy.mock.calls.some(([, init]) => init?.method === 'PATCH')).toBe(true);
  expect(section('Series & tags')).toHaveAttribute('open');
  expect(series).toHaveAttribute('aria-invalid', 'true');
});

it('keeps optional edits when collapsed and guards cancellation', async () => {
  const user = userEvent.setup();
  vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json({ data: [] }));
  renderForm('create');

  const summary = screen.getByText('Series & tags', { selector: 'summary' });
  await user.click(summary);
  await user.type(screen.getByLabelText(/Topic tags/), 'rust');
  await user.click(summary);
  expect(section('Series & tags')).not.toHaveAttribute('open');
  await user.click(screen.getByRole('link', { name: 'Cancel' }));
  expect(await screen.findByRole('dialog')).toHaveAccessibleName('Leave without saving?');

  await user.click(screen.getByRole('button', { name: 'Stay on page' }));
  await user.click(summary);
  expect(screen.getByLabelText(/Topic tags/)).toHaveValue('rust');
});

it('hides speaker settings when CFP is off and saves without hidden invalid limits', async () => {
  const user = userEvent.setup();
  setCsrfToken('test-csrf');
  const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json(event));
  renderForm('edit');
  const cfp = await screen.findByRole('checkbox', { name: /Allow users to submit speaker proposals/ });
  await user.click(cfp);
  expect(section('Speaker settings')).not.toHaveAttribute('open');
  await user.click(screen.getByText('Speaker settings', { selector: 'summary' }));
  const limit = screen.getByLabelText('Maximum approved speakers');
  fireEvent.change(limit, { target: { value: '0' } });
  await user.click(screen.getByText('Speaker settings', { selector: 'summary' }));
  await user.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(await screen.findByText('Maximum speakers must be from 1 to 1000.')).toBeVisible();
  expect(section('Speaker settings')).toHaveAttribute('open');
  await waitFor(() => expect(limit).toHaveFocus());

  await user.click(cfp);
  expect(screen.queryByText('Speaker settings', { selector: 'summary' })).not.toBeInTheDocument();
  expect(screen.queryByLabelText('Maximum approved speakers')).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Save changes' }));

  expect(await screen.findByRole('heading', { name: 'Event details' })).toBeVisible();
  // Proposals end where they started (off): neither the switch nor the hidden invalid limit is sent.
  const request = fetchSpy.mock.calls.find(([, init]) => init?.method === 'PATCH');
  const body = JSON.parse(String(request?.[1]?.body));
  expect(body).not.toHaveProperty('speaker_applications_enabled');
  expect(body).not.toHaveProperty('max_speakers');
});

it.each(['create', 'edit'] as const)('submits all six schedule fields as the same UTC instants in %s mode', async (mode) => {
  setCsrfToken('test-csrf');
  const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json(event));
  const user = userEvent.setup();
  renderForm(mode);

  const name = await screen.findByLabelText(/Event name/);
  if (mode === 'create') {
    fireEvent.change(name, { target: { value: 'Clock test event' } });
    fireEvent.change(screen.getByLabelText(/Event description/, { selector: 'textarea' }), {
      target: { value: 'Event description' },
    });
    fireEvent.change(screen.getByLabelText(/Venue name/), { target: { value: 'Main hall' } });
  }

  if (!section('Registration window').open) {
    await user.click(section('Registration window').querySelector('summary')!);
  }
  await user.click(screen.getByRole('checkbox', { name: /Allow users to submit speaker proposals/ }));
  await user.click(screen.getByText('Speaker settings', { selector: 'summary' }));

  for (const [label, value] of [
    [/Start time/, '2027-03-20T00:15'],
    [/End time/, '2027-03-20T23:45'],
    [/Registration opens/, '2027-03-10T12:15'],
    [/Registration deadline/, '2027-03-16T13:45'],
    [/Speaker proposal deadline/, '2027-03-15T11:45'],
    [/Slide submission and edit deadline/, '2027-03-19T18:30'],
  ] as const) {
    changeDateTime24(screen.getByLabelText(label), value);
  }
  expect(screen.getByRole('status', { name: 'Schedule summary' })).toHaveTextContent('00:15 to 23:45');
  expect(section('Registration window')).toHaveTextContent('13:45');
  expect(section('Speaker settings')).toHaveTextContent('11:45');
  expect(section('Speaker settings')).toHaveTextContent('18:30');

  await user.click(screen.getByRole('button', { name: mode === 'create' ? 'Create event draft' : 'Save changes' }));
  const method = mode === 'create' ? 'POST' : 'PATCH';
  await waitFor(() => expect(fetchSpy.mock.calls.some(([, init]) => init?.method === method)).toBe(true));
  const request = fetchSpy.mock.calls.find(([, init]) => init?.method === method);
  expect(JSON.parse(String(request?.[1]?.body))).toMatchObject({
    timezone: 'Asia/Ho_Chi_Minh',
    starts_at: '2027-03-19T17:15:00.000Z',
    ends_at: '2027-03-20T16:45:00.000Z',
    registration_opens_at: '2027-03-10T05:15:00.000Z',
    registration_closes_at: '2027-03-16T06:45:00.000Z',
    speaker_application_closes_at: '2027-03-15T04:45:00.000Z',
    speaker_materials_closes_at: '2027-03-19T11:30:00.000Z',
  });
});

describe('Round 7 event form', () => {
  function setTime(label: RegExp | string, value: string) {
    changeDateTime24(screen.getByLabelText(label), value);
  }

  function timeFor(id: string) {
    return document.getElementById(id + '-time')!;
  }

  function schedulePreview() {
    return screen.getByRole('status', { name: 'Schedule summary' });
  }

  const notice = 'Saving will queue a schedule-change notice to registrants.';

  it('summarizes overnight dates and duration and clears the preview on incomplete input', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json({ data: [] }));
    renderForm('create');
    fireEvent.click(screen.getByText('Series & tags', { selector: 'summary' }));
    await waitFor(() => expect(screen.queryByText('Loading series…')).not.toBeInTheDocument());
    setTime(/Start time/, '2027-03-20T23:30');
    setTime(/End time/, '2027-03-21T01:00');
    expect(schedulePreview()).toHaveTextContent('Mar 20, 2027, 23:30 to Mar 21, 2027, 01:00 (GMT+7)');
    expect(schedulePreview()).toHaveTextContent('1 hour and 30 minutes');

    setTime(/Start time/, '2027-03-20T12:00');
    expect(screen.getByText('12 PM = noon (12:00)')).toBeVisible();
    setTime(/Start time/, '2027-03-20T00:00');
    expect(screen.getByText('12 AM = start of day (00:00)')).toBeVisible();
    fireEvent.change(timeFor('ev-ends-at'), { target: { value: '01:' } });
    expect(schedulePreview()).toBeEmptyDOMElement();
  });

  it('follows start until the end is edited by hand', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => Response.json({ data: [] }));
    renderForm('create');
    fireEvent.click(screen.getByText('Series & tags', { selector: 'summary' }));
    await waitFor(() => expect(screen.queryByText('Loading series…')).not.toBeInTheDocument());
    expect(screen.queryByRole('button', { name: '90 min' })).not.toBeInTheDocument();
    setTime(/Start time/, '2027-03-20T23:30');
    const end = screen.getByLabelText(/End time/);
    fireEvent.click(screen.getByRole('button', { name: '1 h' }));
    expect(dateTime24Value(end)).toBe('2027-03-21T00:30');
    fireEvent.click(screen.getByRole('button', { name: '90 min' }));
    expect(screen.getByRole('button', { name: '90 min' })).toHaveAttribute('aria-pressed', 'true');
    expect(dateTime24Value(end)).toBe('2027-03-21T01:00');

    setTime(/Start time/, '2027-03-24T18:00');
    expect(dateTime24Value(end)).toBe('2027-03-24T19:30');
    setTime(/End time/, '2027-03-25T19:30');
    expect(screen.getByRole('button', { name: 'Custom end' })).toHaveAttribute('aria-pressed', 'true');
    setTime(/Start time/, '2027-03-24T20:00');
    expect(dateTime24Value(end)).toBe('2027-03-25T19:30');
  });

  it('uses elapsed time across DST and keeps a repeated-hour end when switching to Custom', async () => {
    setCsrfToken('test-csrf');
    const fixture = {
      ...emptyOptionalEvent, timezone: 'America/Los_Angeles',
      starts_at: '2027-11-07T07:30:00Z', ends_at: '2027-11-07T10:30:00Z',
    };
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : fixture));
    renderForm('edit');
    const custom = await screen.findByRole('button', { name: 'Custom end' });
    expect(custom).toHaveAttribute('aria-pressed', 'true');
    const end = screen.getByLabelText(/End time/);
    expect(dateTime24Value(end)).toBe('2027-11-07T02:30');
    fireEvent.click(screen.getByRole('button', { name: '2 h' }));
    expect(dateTime24Value(end)).toBe('2027-11-07T01:30');
    expect(schedulePreview()).toHaveTextContent('00:30 (GMT-7) to 01:30 (GMT-8)');
    expect(schedulePreview()).toHaveTextContent('2 hours');
    fireEvent.click(custom);
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(fetchSpy.mock.calls.find(([, init]) => init?.method === 'PATCH')).toBeDefined());
    const patch = fetchSpy.mock.calls.find(([, init]) => init?.method === 'PATCH');
    expect(JSON.parse(String(patch?.[1]?.body)).ends_at).toBe('2027-11-07T09:30:00.000Z');
  });

  it('reopens schedule sections on a start change, names the conflicting moments and reuses Save focus', async () => {
    const fixture = {
      ...event,
      speaker_application_window: { enabled: true, is_open: false, closes_at: '2026-12-16T02:00:00Z' },
      speaker_materials_closes_at: '2026-12-19T03:00:00Z',
    };
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : fixture));
    renderForm('edit');
    await screen.findByLabelText(/Event name/);
    section('Registration window').open = false;
    section('Speaker settings').open = false;

    setTime(/Start time/, '2026-12-15T08:00');
    expect(section('Registration window')).toHaveAttribute('open');
    expect(section('Speaker settings')).toHaveAttribute('open');
    expect(timeFor('ev-reg-close')).toHaveAccessibleDescription(/Registration deadline \(Dec 16, 2026, 9:00 AM \(GMT\+7\)\).*Start time \(Dec 15, 2026, 8:00 AM/);
    expect(timeFor('ev-mat-close')).toHaveAccessibleDescription(/Slide submission and edit deadline .*Start time/);
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(timeFor('ev-reg-close')).toHaveFocus();
    expect(fetchSpy.mock.calls.some(([, init]) => init?.method === 'PATCH')).toBe(false);
  });

  it('validates on leaving the date/time group and mirrors strict and equal-allowed comparisons', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : {
        ...emptyOptionalEvent, speaker_application_window: { enabled: true, is_open: false, closes_at: null },
      }));
    renderForm('edit');
    await screen.findByLabelText(/Event name/);
    fireEvent.click(section('Registration window').querySelector('summary')!);
    fireEvent.click(screen.getByText('Speaker settings', { selector: 'summary' }));
    const startTime = '2026-12-20T09:00';
    setTime(/Registration opens/, startTime);
    setTime(/Registration deadline/, startTime);
    setTime('Speaker proposal deadline', startTime);
    setTime('Slide submission and edit deadline', startTime);
    const opens = timeFor('ev-reg-open');
    const closes = timeFor('ev-reg-close');
    expect(opens).not.toHaveAttribute('aria-invalid', 'true');
    fireEvent.blur(opens, { relatedTarget: screen.getByLabelText(/Registration opens/) });
    expect(opens).not.toHaveAttribute('aria-invalid', 'true');
    fireEvent.blur(opens, { relatedTarget: closes });
    expect(opens).toHaveAccessibleDescription(/Registration opens .*must be before Registration deadline/);
    for (const valid of [closes, timeFor('ev-spk-close'), timeFor('ev-mat-close')]) {
      expect(valid).not.toHaveAttribute('aria-invalid', 'true');
    }
    setTime(/Registration deadline/, '2026-12-20T08:59');
    expect(timeFor('ev-spk-close')).toHaveAccessibleDescription(/Speaker proposal deadline .*Registration deadline/);
    setTime(/Registration opens/, '2026-12-18T09:00');
    expect(opens).not.toHaveAttribute('aria-invalid', 'true');
    fireEvent.click(screen.getByRole('checkbox', { name: /Allow users to submit speaker proposals/ }));
    expect(screen.queryByText('Speaker settings', { selector: 'summary' })).not.toBeInTheDocument();
    setTime(/End time/, startTime);
    expect(timeFor('ev-ends-at')).toHaveAccessibleDescription(/End time .*must be after Start time/);
    expect(schedulePreview()).toBeEmptyDOMElement();
  });

  it.each(['draft', 'published'] as const)('only warns for material changes on a future published event (%s)', async (status) => {
    const fixture = {
      ...emptyOptionalEvent, status, starts_at: '2090-10-20T02:00:00Z', ends_at: '2090-10-20T04:00:00Z',
      location: { type: 'hybrid', online_url: 'https://example.com/old', venue_address: null, venue_name: 'Main hall' },
    };
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : fixture));
    renderForm('edit');
    const link = await screen.findByLabelText(/Online attendance link/);
    fireEvent.change(link, { target: { value: 'https://example.com/new' } });
    expect(screen.queryByText(notice)).not.toBeInTheDocument();
    const zone = screen.getByLabelText('Event time zone');
    fireEvent.change(zone, { target: { value: 'Asia/Tokyo' } });
    if (status === 'draft') {
      expect(screen.queryByText(notice)).not.toBeInTheDocument();
      return;
    }
    expect(screen.getByText(notice)).toBeVisible();
    expect(screen.getByText('Time zone', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/Asia\/Ho_Chi_Minh.*→.*Asia\/Tokyo/);
    expect(screen.getByText('Start time', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/9:00 AM \(GMT\+7\).*→.*11:00 AM \(GMT\+9\)/);
    fireEvent.change(zone, { target: { value: 'Asia/Ho_Chi_Minh' } });
    expect(screen.queryByText(notice)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Venue name/), { target: { value: ' New hall ' } });
    expect(screen.getByText('Location', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/Main hall.*→.*New hall/);
    setTime(/Start time/, '2020-10-20T09:00');
    expect(screen.queryByText(notice)).not.toBeInTheDocument();
    setTime(/Start time/, '2090-10-20T10:00');
    setTime(/End time/, '2090-10-20T11:30');
    expect(screen.getByText('Start time', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/9:00 AM.*→.*10:00 AM/);
    expect(screen.getByText('End time', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/11:00 AM.*→.*11:30 AM/);
  });

  it('shows saved schedule times across a time-zone date change and preserves their precision on save', async () => {
    const fixture = {
      ...emptyOptionalEvent,
      status: 'published',
      starts_at: '2090-10-20T16:00:44Z',
      ends_at: '2090-10-20T19:30:49Z',
    };
    setCsrfToken('test-csrf');
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : fixture));
    renderForm('edit');
    await screen.findByLabelText(/Event name/);

    expect(timeFor('ev-starts-at')).toHaveValue('11:00');
    expect(schedulePreview()).toHaveTextContent(
      'The event runs Oct 20, 2090, 23:00 to Oct 21, 2090, 02:30 (GMT+7) for 3 hours and 30 minutes.',
    );

    fireEvent.change(screen.getByLabelText('Event time zone'), { target: { value: 'Asia/Tokyo' } });
    expect(screen.getByText(notice)).toBeVisible();
    expect(screen.getByText('Start time', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/11:00 PM \(GMT\+7\).*→.*1:00 AM \(GMT\+9\)/);
    expect(screen.getByText('End time', { selector: 'dt' }).nextElementSibling)
      .toHaveTextContent(/2:30 AM \(GMT\+7\).*→.*4:30 AM \(GMT\+9\)/);
    expect(schedulePreview()).toHaveTextContent('Oct 21, 2090, 01:00 to 04:30 (GMT+9) for 3 hours and 30 minutes.');

    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await screen.findByRole('heading', { name: 'Event details' });
    const patch = fetchSpy.mock.calls.find(([, init]) => init?.method === 'PATCH');
    expect(JSON.parse(String(patch?.[1]?.body))).toMatchObject({
      timezone: 'Asia/Tokyo',
      starts_at: fixture.starts_at,
      ends_at: fixture.ends_at,
    });
  });

  it('keeps the capacity count visible and uses a newer server count without resetting form edits', async () => {
    setCsrfToken('test-csrf');
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      if (String(input).includes('/series')) return Response.json({ data: [] });
      if (init?.method === 'PATCH') return Response.json({
        error: 'capacity_below_registrations', errors: { requested_capacity: 35, registered_count: 36 },
      }, { status: 409 });
      return Response.json({ ...event, registered_count: 35 });
    });
    renderForm('edit');
    const target = await screen.findByLabelText(/Target capacity/);
    expect(target).toHaveAccessibleDescription(/Registered 35 · Target must be at least 35/);
    fireEvent.change(target, { target: { value: '30' } });
    expect(target).toHaveAttribute('aria-invalid', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(target).toHaveFocus();
    expect(fetchSpy.mock.calls.some(([, init]) => init?.method === 'PATCH')).toBe(false);

    fireEvent.change(target, { target: { value: '35' } });
    fireEvent.change(screen.getByLabelText(/Event name/), { target: { value: 'Updated event title' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(target).toHaveAccessibleDescription(/Registered 36 · Target must be at least 36/));
    expect(target).toHaveValue(35);
    expect(target).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText(/Event name/)).toHaveValue('Updated event title');
  });

  it.each(['standalone', 'assigned'] as const)('retains the %s series choice across a failed load and a late retry', async (choice) => {
    const assigned = { id: 'assigned', title: 'Assigned series' };
    type Resolve = (response: Response) => void;
    const queued: Resolve[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      String(input).includes('/series')
        ? new Promise<Response>((resolve) => queued.push(resolve))
        : Response.json({ ...event, registered_count: null, series: assigned }));
    const user = userEvent.setup();
    renderForm('edit');
    const series = await screen.findByLabelText(/Event series/);
    expect(series).toHaveValue('assigned');
    expect(screen.getByText('Loading series…')).toBeVisible();
    expect(screen.queryByText(/Registered \d+ · Target/)).not.toBeInTheDocument();
    queued[0](Response.json({ message: 'Series unavailable' }, { status: 403 }));
    expect(await screen.findByText('Could not load series')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(screen.getByText('Loading series…')).toBeVisible();
    if (choice === 'standalone') await user.selectOptions(series, '');
    queued[1](Response.json({ data: [{ id: 'another', title: 'Another series' }] }));
    expect(await screen.findByRole('option', { name: 'Another series' })).toBeInTheDocument();
    expect(series).toHaveValue(choice === 'assigned' ? 'assigned' : '');
    expect(screen.getByRole('option', { name: 'Assigned series' })).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'Cancel' }));
    if (choice === 'assigned') {
      expect(await screen.findByRole('heading', { name: 'Event details' })).toBeVisible();
    } else {
      expect(await screen.findByRole('dialog', { name: 'Leave without saving?' })).toBeVisible();
    }
  });
});

it('keeps a draft started while a delayed event reload is pending', async () => {
  const replies: Array<(response: Response) => void> = [];
  let loaded = false;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    if (String(input).includes('/series')) return Response.json({ data: [] });
    if (loaded) return new Promise<Response>((resolve) => replies.push(resolve));
    loaded = true;
    return Response.json(event);
  });
  renderForm('edit');
  const title = await screen.findByLabelText(/Event name/);
  const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
    options.topics.includes('event:edit-event:detail')).pop()![0];

  await act(async () => stream.onEvent?.([]));
  expect(replies).toHaveLength(1);
  fireEvent.change(title, { target: { value: 'Unsaved title' } });
  changeDateTime24(screen.getByLabelText(/Start time/), '2026-12-20T09:15');
  await act(async () => replies[0](Response.json({ ...event, title: 'Remote title' })));

  expect(title).toHaveValue('Unsaved title');
  expect(dateTime24Value(screen.getByLabelText(/Start time/))).toBe('2026-12-20T09:15');
  expect(screen.getByRole('button', { name: 'Sync latest' })).toBeVisible();

  fireEvent.click(screen.getByRole('button', { name: 'Sync latest' }));
  expect(replies).toHaveLength(2);
  fireEvent.change(title, { target: { value: 'Edited during manual sync' } });
  await act(async () => replies[1](Response.json({ ...event, title: 'Synced title' })));
  expect(title).toHaveValue('Edited during manual sync');
  expect(screen.getByRole('button', { name: 'Sync latest' })).toBeVisible();

  fireEvent.click(screen.getByRole('button', { name: 'Sync latest' }));
  await act(async () => replies[2](Response.json({ ...event, title: 'Synced title' })));
  expect(title).toHaveValue('Synced title');
  expect(screen.queryByRole('button', { name: 'Sync latest' })).not.toBeInTheDocument();
});

it('applies only the latest event reload when stream responses arrive in reverse order', async () => {
  const replies: Array<(response: Response) => void> = [];
  let loaded = false;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    if (String(input).includes('/series')) return Response.json({ data: [] });
    if (loaded) return new Promise<Response>((resolve) => replies.push(resolve));
    loaded = true;
    return Response.json(event);
  });
  renderForm('edit');
  const title = await screen.findByLabelText(/Event name/);
  const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
    options.topics.includes('event:edit-event:detail')).pop()![0];
  await act(async () => stream.onEvent?.([]));
  await act(async () => stream.onResync?.({ reason: 'reconnected' }));
  expect(replies).toHaveLength(2);
  await act(async () => replies[1](Response.json({ ...event, title: 'New event title' })));
  await act(async () => replies[0](Response.json({ ...event, title: 'Stale event title' })));
  expect(title).toHaveValue('New event title');
});

describe('Event features', () => {
  const published: AdminEventView = {
    ...event,
    status: 'published',
    published_at: '2026-11-01T00:00:00Z',
    qa_require_check_in: true,
  };

  function mockEvent(fixture: AdminEventView) {
    return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      Response.json(String(input).includes('/series') ? { data: [] } : fixture));
  }

  function patchBody(fetchSpy: ReturnType<typeof mockEvent>) {
    const request = fetchSpy.mock.calls.find(([, init]) => init?.method === 'PATCH');
    return JSON.parse(String(request?.[1]?.body)) as Record<string, unknown>;
  }

  it('shows the saved switches and saves only the one that changed after publish', async () => {
    const user = userEvent.setup();
    setCsrfToken('test-csrf');
    const fetchSpy = mockEvent({ ...published, networking_directory_enabled: false });
    renderForm('edit');

    await screen.findByDisplayValue(published.title);
    fireEvent.click(section('Participation options').querySelector('summary')!);
    const engagement = screen.getByRole('checkbox', { name: 'Enable live reactions and presence' });
    expect(screen.getByRole('checkbox', { name: 'Enable live event & session Q&A' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Require event check-in before posting Q&A questions' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Enable opt-in Attendee Networking Directory' })).not.toBeChecked();
    expect(engagement).toBeChecked();

    await user.click(engagement);
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByRole('heading', { name: 'Event details' })).toBeVisible();
    expect(patchBody(fetchSpy)).toEqual({ live_engagement_enabled: false });
  });

  it('keeps the check-in rule while Q&A is off', async () => {
    const user = userEvent.setup();
    setCsrfToken('test-csrf');
    const fetchSpy = mockEvent(published);
    renderForm('edit');

    await screen.findByDisplayValue(published.title);
    fireEvent.click(section('Participation options').querySelector('summary')!);
    await user.click(screen.getByRole('checkbox', { name: 'Enable live event & session Q&A' }));
    expect(screen.queryByRole('checkbox', { name: /Require event check-in/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByRole('heading', { name: 'Event details' })).toBeVisible();
    expect(patchBody(fetchSpy)).toEqual({ qa_enabled: false });
  });

  it.each(['completed', 'cancelled'] as const)('explains that a %s event can no longer be edited', async (status) => {
    mockEvent({ ...published, status });
    renderForm('edit');
    expect(await screen.findByText(/can no longer be changed/)).toBeVisible();
    expect(screen.getByText(status === 'completed' ? 'This event is completed' : 'This event is canceled')).toBeVisible();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  });
});
