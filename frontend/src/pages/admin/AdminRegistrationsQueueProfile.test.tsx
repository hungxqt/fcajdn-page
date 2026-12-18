import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminRegistrationDetailPage } from './AdminRegistrationDetailPage';
import { AdminRegistrationsQueuePage } from './AdminRegistrationsQueuePage';
import type { AdminRegistrationView } from '../../types/api';

const item: AdminRegistrationView = {
  id: 'reg-1',
  status: 'pending',
  effective_status: 'pending',
  pending_age_seconds: 3600,
  applied_at: '2026-12-01T00:00:00Z',
  registered_at: null,
  cancelled_at: null,
  applicant: {
    id: 'user-1',
    name: 'Tran Minh',
    email: 'minh@example.test',
    status: 'active',
    occupation_status: 'student',
    school_name: 'Uni X',
    job_title: null,
    company_name: null,
    cloud_experience_band: '1_3',
    linkedin_url: 'https://www.linkedin.com/in/minh',
    facebook_url: 'https://www.facebook.com/minh',
  },
  event: {
    id: 'ev-1', title: 'Cloud day', status: 'published', starts_at: new Date(Date.now() + 86_400_000).toISOString(),
    capacity: 10, registered_count: 2, seats_remaining: 8,
  },
  applicant_attendance: { checked_in_count: 0, tracked_completed_registered_count: 0, no_show_count: 0, cancelled_after_approval: 0, admin_revoked: 0 },
  application: null,
  has_checked_in: false,
  review: { can_approve: true, can_reject: true, can_revoke: true, approve_blocked_reason: null, reject_blocked_reason: null, revoke_blocked_reason: null },
  active_restriction: null,
};

function QueueLocation() {
  const { search } = useLocation();
  return <output aria-label="Queue URL">{search}</output>;
}

it('shows all statuses, clears the pending-only filter, and selects only pending rows', async () => {
  const registered: AdminRegistrationView = {
    ...item, id: 'reg-2', status: 'registered', effective_status: 'registered',
    applicant: { ...item.applicant, name: 'Registered person' },
    review: { ...item.review, can_approve: false, approve_blocked_reason: 'not_pending' },
  };
  const urls: URL[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'https://example.test');
    if (url.pathname.endsWith('/admin/events')) {
      return new Response(JSON.stringify({ data: [] }), { headers: { 'Content-Type': 'application/json' } });
    }
    urls.push(url);
    const mixed = url.searchParams.get('status') === 'all';
    return new Response(JSON.stringify({
      data: mixed ? [item, registered] : [item],
      meta: { page: 1, page_size: 20, total_items: mixed ? 2 : 1, total_pages: 1 },
    }), { headers: { 'Content-Type': 'application/json' } });
  });
  render(
    <MemoryRouter initialEntries={['/admin/registrations?stale_hours=48&page=2']}>
      <QueueLocation />
      <AdminRegistrationsQueuePage />
    </MemoryRouter>,
  );

  await screen.findByRole('button', { name: item.applicant.name });
  expect(urls[0].searchParams.get('status')).toBe('pending');
  expect(urls[0].searchParams.get('stale_hours')).toBe('48');
  fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'all' } });
  const registeredRow = (await screen.findByRole('button', { name: registered.applicant.name })).closest('tr')!;
  expect(urls.at(-1)?.searchParams.get('status')).toBe('all');
  expect(urls.at(-1)?.searchParams.has('stale_hours')).toBe(false);
  expect(urls.at(-1)?.searchParams.get('page')).toBe('1');
  const location = new URLSearchParams(screen.getByLabelText('Queue URL').textContent ?? '');
  expect(location.get('status')).toBe('all');
  expect(location.has('stale_hours')).toBe(false);
  expect(within(registeredRow).queryByRole('button', { name: 'Quick approve' })).toBeNull();
  expect(within(registeredRow).queryAllByRole('checkbox').every((checkbox) => checkbox.matches(':disabled'))).toBe(true);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Select all visible applications' }));
  expect(screen.getByRole('button', { name: 'Approve selected (1)' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Reject selected (1)' })).toBeEnabled();
});

it('warns about invalid profile links and keeps them out of the applicant dialog', async () => {
  const legacy = {
    ...item,
    applicant: { ...item.applicant, linkedin_url: 'https://n/a', facebook_url: null, invalid_facebook_url: true },
  };
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(Response.json({
    data: [legacy],
    meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
  }));
  render(<MemoryRouter><AdminRegistrationsQueuePage /></MemoryRouter>);

  fireEvent.click(await screen.findByRole('button', { name: legacy.applicant.name }));
  const dialog = within(await screen.findByRole('dialog', { name: 'Applicant profile' }));
  expect(dialog.getByText('Invalid LinkedIn link')).toBeInTheDocument();
  expect(dialog.getByText('Invalid Facebook link')).toBeInTheDocument();
  expect(dialog.queryByRole('link', { name: /open (LinkedIn|Facebook) profile/i })).toBeNull();
});

it('restores a scoped page through the detail error view and focuses the nearest remaining row', async () => {
  const next = { ...item, id: 'reg-2', applicant: { ...item.applicant, name: 'Next applicant' } };
  const otherEvent = { ...item.event, id: 'ev-2', title: 'Community day' };
  const requests: URL[] = [];
  let removeFirst = false;
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'https://example.test');
    if (url.pathname.endsWith('/admin/events')) return Response.json({ data: [item.event, otherEvent] });
    if (url.pathname.endsWith('/admin/registrations/reg-1')) return Response.json({ error: 'not_found' }, { status: 404 });
    requests.push(url);
    return Response.json({
      data: removeFirst ? [next] : [item, next],
      meta: { page: 2, page_size: 20, total_items: 22, total_pages: 2 },
    });
  });
  const filters = 'event_id=ev-1&status=pending&stale_hours=48&q=Tran+Minh&sort=applied_at&occupation_status=student&cloud_experience_band=1_3&has_links=true&page=2';
  render(<MemoryRouter initialEntries={['/admin/registrations?' + filters]}>
    <QueueLocation />
    <Routes>
      <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
      <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
    </Routes>
  </MemoryRouter>);

  fireEvent.click(await screen.findByRole('button', { name: 'Review application from Tran Minh' }));
  expect(screen.getByLabelText('Queue URL')).toBeEmptyDOMElement();
  await screen.findByText('Could not load registration details');
  removeFirst = true;
  fireEvent.click(screen.getByRole('link', { name: 'Back to queue' }));
  const review = await screen.findByRole('button', { name: 'Review application from Next applicant' });
  await waitFor(() => expect(review).toHaveFocus());
  expect(screen.getByLabelText('Queue URL')).toHaveTextContent('?' + filters);
  expect(requests.at(-1)?.searchParams.get('event_id')).toBe('ev-1');
  expect(requests.at(-1)?.searchParams.get('page')).toBe('2');
});

it.each([20, 0])('restores the queue after approval when %i applications remain', async (remaining) => {
  setCsrfToken('csrf-admin');
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  const previousRows = Array.from({ length: remaining }, (_, index) => ({
    ...item,
    id: `previous-${index + 1}`,
    applicant: { ...item.applicant, name: `Previous applicant ${index + 1}` },
  }));
  const startingPage = remaining ? 2 : 1;
  const filters = new URLSearchParams({ event_id: item.event.id, status: 'pending', page: String(startingPage) });
  const requestedPages: number[] = [];
  let approved = false;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'https://example.test');
    if (url.pathname.endsWith('/admin/events')) return Response.json({ data: [item.event] });
    if (url.pathname.endsWith('/approve')) {
      approved = true;
      return Response.json({ ...item, status: 'registered', effective_status: 'registered' });
    }
    if (url.pathname.endsWith('/' + item.id)) return Response.json(item);
    if (!url.pathname.endsWith('/admin/registrations')) return Response.json(item.event);
    const page = Number(url.searchParams.get('page'));
    requestedPages.push(page);
    return Response.json({
      data: approved ? (page === 1 ? previousRows : []) : [item],
      meta: { page, page_size: 20, total_items: approved ? remaining : remaining + 1, total_pages: approved ? Math.ceil(remaining / 20) : startingPage },
    });
  });
  try {
    render(<MemoryRouter initialEntries={['/admin/registrations?' + filters]}>
      <QueueLocation />
      <Routes>
        <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
      </Routes>
    </MemoryRouter>);
    fireEvent.click(await screen.findByRole('button', { name: 'Review application from Tran Minh' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Approve application' }));
    await screen.findByText(/Attendance application approved/);
    fireEvent.click(screen.getByRole('link', { name: 'Back to queue' }));

    if (remaining) {
      const review = await screen.findByRole('button', { name: 'Review application from Previous applicant 20' });
      await waitFor(() => expect(review).toHaveFocus());
      expect(requestedPages).toEqual([2, 2, 1]);
    } else {
      const empty = await screen.findByText('No registrations pending review');
      await waitFor(() => expect(empty.closest('[tabindex="-1"]')).toHaveFocus());
      expect(requestedPages).toEqual([1, 1]);
    }
    filters.set('page', '1');
    expect(screen.getByLabelText('Queue URL')).toHaveTextContent('?' + filters);
  } finally {
    clearCsrfToken();
  }
});

describe('admin queue batch permissions', () => {
  function renderAllStatuses(rows: AdminRegistrationView[]) {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({
      data: rows,
      meta: { page: 1, page_size: 20, total_items: rows.length, total_pages: 1 },
    }), { headers: { 'Content-Type': 'application/json' } }));
    render(
      <MemoryRouter initialEntries={['/admin/registrations?status=all']}>
        <AdminRegistrationsQueuePage />
      </MemoryRouter>,
    );
  }

  it('allows only batch rejection for pending applications after a published event starts', async () => {
    renderAllStatuses([{
      ...item,
      effective_status: 'application_expired',
      event: { ...item.event, starts_at: '2026-01-01T00:00:00Z' },
      review: { ...item.review, can_approve: false, approve_blocked_reason: 'started' },
    }]);

    const checkbox = await screen.findByRole('checkbox', { name: 'Select application from Tran Minh' });
    expect(checkbox).toBeEnabled();
    fireEvent.click(checkbox);
    expect(screen.getByRole('button', { name: 'Approve selected (1)' })).toBeDisabled();
    const rejectButton = screen.getByRole('button', { name: 'Reject selected (1)' });
    expect(rejectButton).toBeEnabled();
    fireEvent.click(rejectButton);
    expect(await screen.findByRole('dialog', { name: 'Batch reject (1 applications)' })).toBeInTheDocument();
  });

  it('excludes pending applications from completed events from row and bulk selection', async () => {
    renderAllStatuses([item, {
      ...item,
      id: 'reg-2',
      effective_status: 'application_expired',
      applicant: { ...item.applicant, id: 'user-2', name: 'Locked applicant' },
      event: { ...item.event, id: 'ev-2', status: 'completed', starts_at: '2026-01-01T00:00:00Z' },
      review: {
        can_approve: false, can_reject: false, can_revoke: false,
        approve_blocked_reason: 'event_not_open',
        reject_blocked_reason: 'event_not_open',
        revoke_blocked_reason: 'event_not_open',
      },
    }]);

    const locked = await screen.findByRole('checkbox', { name: 'Select application from Locked applicant' });
    expect(locked).toBeDisabled();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select all visible applications' }));
    expect(locked).not.toBeChecked();
    expect(screen.getByRole('button', { name: 'Approve selected (1)' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Reject selected (1)' })).toBeEnabled();
  });

  it('requires every selected application from the same event to allow approval', async () => {
    renderAllStatuses([item, {
      ...item,
      id: 'reg-2',
      applicant: { ...item.applicant, id: 'user-2', name: 'Inactive applicant', status: 'suspended' },
      review: { ...item.review, can_approve: false, approve_blocked_reason: 'applicant_not_active' },
    }]);

    const eligible = await screen.findByRole('checkbox', { name: 'Select application from Tran Minh' });
    fireEvent.click(eligible);
    expect(screen.getByRole('button', { name: 'Approve selected (1)' })).toBeEnabled();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Inactive applicant' }));
    expect(screen.getByRole('button', { name: 'Approve selected (2)' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Reject selected (2)' })).toBeEnabled();
  });
});

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe('compact admin review queue', () => {
  function renderQueue({ mobile = false, url = '', empty = false, legacy = false } = {}) {
    vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
      matches: mobile && query === '(max-width: 1023px)', addEventListener: vi.fn(), removeEventListener: vi.fn(),
    })));
    const registration = {
      ...item,
      review: { ...item.review, can_approve: false, approve_blocked_reason: 'started' },
      application: { answers: [{ question_key: 'reason' }, { question_key: 'goal' }] },
    };
    const legacyRegistration = { ...item, id: 'reg-legacy', application: {} };
    const queueUrls: URL[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const request = new URL(String(input), 'https://example.test');
      const page = Number(request.searchParams.get('page') ?? 1);
      let response: object;
      if (request.pathname.endsWith('/admin/events')) {
        response = { data: [item.event] };
      } else if (request.pathname.endsWith('/admin/events/ev-older')) {
        response = { ...item.event, id: 'ev-older', title: 'Older workshop' };
      } else {
        queueUrls.push(request);
        response = { data: empty ? [] : legacy ? [registration, legacyRegistration] : [registration], meta: { page, page_size: 20, total_items: empty ? 0 : 21, total_pages: empty ? 0 : 2 } };
      }
      return new Response(JSON.stringify(response), { headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations' + url]}>
      <QueueLocation />
      <AdminRegistrationsQueuePage />
    </MemoryRouter>);
    return queueUrls;
  }

  it('keeps all desktop columns in a fixed table with clamped content and an inline approval reason', async () => {
    renderQueue();
    const name = await screen.findByRole('button', { name: item.applicant.name });
    const row = name.closest('tr')!;
    expect(row.closest('table')).toHaveClass('table-fixed');
    const actionsHeader = screen.getByRole('columnheader', { name: 'Actions' });
    expect(actionsHeader).toHaveClass('w-26');
    expect(screen.getByRole('columnheader', { name: 'Status' })).toHaveClass('w-40');
    expect(actionsHeader).not.toHaveAttribute('style');
    expect(name).toHaveAttribute('title', item.applicant.name);
    expect(name).toHaveClass('truncate');
    expect(within(row).getByTitle(item.applicant.email)).toHaveClass('truncate');
    expect(within(row).getByTitle(item.event.title)).toHaveClass('truncate');
    expect(within(row).getByText('2/10 seats · 2 custom answers')).toHaveClass('truncate');
    expect(within(row).getByText('Pending review')).toHaveClass('whitespace-nowrap');
    expect(within(row).queryByRole('button', { name: 'Quick approve' })).toBeNull();
    const blocked = within(row).getByTestId('approval-blocked');
    expect(blocked).toHaveAttribute('title', expect.stringMatching(/^Approval blocked: .*event has started/i));
    expect(blocked.querySelector('.sr-only')).toHaveTextContent(/Approval blocked: .*event has started/i);
    expect(name.closest('div')).toContainElement(blocked);
    expect(within(row).queryByText('Approval blocked', { selector: '[data-slot="badge"]' })).not.toBeInTheDocument();
    expect(within(row).getByText('Pending review').closest('td')).not.toContainElement(blocked);
    expect(within(row).getByRole('button', { name: /Review application from/ })).toBeEnabled();
  });

  it('opens advanced filters, counts active filters, and keeps them visible until cleared', async () => {
    renderQueue({ mobile: true });
    const more = await screen.findByRole('button', { name: 'More filters' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByLabelText('Occupation')).not.toBeVisible();
    fireEvent.click(more);
    expect(screen.getByLabelText('Cloud experience')).toBeVisible();
    fireEvent.change(screen.getByLabelText('Profile links'), { target: { value: 'false' } });
    expect(screen.getByRole('button', { name: 'More filters (1)' })).toHaveAttribute('aria-expanded', 'true');
    fireEvent.click(more);
    expect(screen.getByLabelText('Profile links')).toBeVisible();
    fireEvent.change(screen.getByLabelText('Profile links'), { target: { value: '' } });
    fireEvent.click(more);
    expect(screen.getByLabelText('Occupation')).not.toBeVisible();
  });

  it('selects an event from admin events, writes event_id to the URL, and shows capacity once', async () => {
    const urls = renderQueue();
    const select = screen.getByRole('combobox', { name: 'Event' });
    await screen.findByRole('option', { name: item.event.title });
    fireEvent.change(select, { target: { value: item.event.id } });
    await waitFor(() => expect(urls.at(-1)?.searchParams.get('event_id')).toBe(item.event.id));
    expect(screen.getByLabelText('Queue URL')).toHaveTextContent('event_id=ev-1');
    expect(screen.getByText('2/10 seats')).toBeInTheDocument();
    expect(screen.queryByRole('columnheader', { name: 'Event' })).not.toBeInTheDocument();
    expect(screen.getByRole('table')).not.toHaveTextContent(item.event.title);
    expect(screen.getByRole('table')).toHaveTextContent('2 custom answers');
  });

  it('resolves a deep-linked event outside the picker even with no applications', async () => {
    renderQueue({ url: '?event_id=ev-older', empty: true });
    expect(await screen.findByRole('heading', { name: 'Older workshop' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Event' })).toHaveValue('ev-older');
    expect(screen.getByText('2/10 seats')).toBeInTheDocument();
    expect(await screen.findByText('No registrations pending review')).toBeInTheDocument();
  });

  it('keeps the mobile selection beside the clamped name and leaves 44px review targets', async () => {
    renderQueue({ mobile: true });
    const card = await screen.findByRole('article');
    const name = within(card).getByTitle(item.applicant.name);
    const checkbox = within(card).getByRole('checkbox', { name: /select application/i });
    expect(checkbox.parentElement?.parentElement).toContainElement(name);
    expect(checkbox.parentElement).toHaveClass('min-h-11', 'w-11', 'shrink-0');
    expect(within(card).getByTestId('queue-card-header')).toHaveClass('items-center', 'gap-3');
    expect(name).toHaveClass('truncate');
    expect(within(card).getByTitle(item.event.title)).toHaveClass('truncate');
    const waiting = within(card).getByText('1 hr');
    expect(waiting.parentElement).toHaveTextContent('Pending review');
    expect(within(card).getByRole('button', { name: /Review application from/ })).toHaveClass('min-h-11');
  });

  it('renders applications whose answers are missing', async () => {
    renderQueue({ legacy: true });
    const rows = await screen.findAllByRole('button', { name: item.applicant.name });
    expect(rows).toHaveLength(2);
    expect(screen.getByText('2/10 seats')).toBeInTheDocument();
  });

  it('paginates from either end of the queue and keeps twenty rows per page', async () => {
    const urls = renderQueue();
    const [top, bottom] = await screen.findAllByRole('navigation', { name: 'Pagination' });
    const table = screen.getByRole('table');
    expect(top.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());
    await waitFor(() => expect(urls.at(-1)?.searchParams.get('page')).toBe('2'));
    expect(urls.at(-1)?.searchParams.get('page_size')).toBe('20');
    fireEvent.click(within(top).getByRole('button', { name: 'Previous' }));
    await waitFor(() => expect(bottom).toHaveTextContent('Page 1 of 2'));
  });
});

describe('admin review queue applicant profile', () => {
  it('shows the profile with safe external links and sends the profile filters', async () => {
    const urls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      urls.push(String(input));
      return new Response(JSON.stringify({
        data: [item], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
      }), { status: 200, headers: { 'Content-Type': 'application/json' } });
    });
    render(<MemoryRouter initialEntries={['/admin/registrations']}><Routes>
      <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
    </Routes></MemoryRouter>);

    const nameButton = await screen.findByRole('button', { name: item.applicant.name });
    // The queue table stays compact: no profile column, no links until the dialog is opened.
    expect(screen.queryByRole('columnheader', { name: 'Profile' })).toBeNull();
    expect(screen.queryByText('Student at Uni X')).toBeNull();
    expect(screen.queryByRole('link', { name: /LinkedIn/ })).toBeNull();

    fireEvent.click(nameButton);
    const dialog = await screen.findByRole('dialog', { name: 'Applicant profile' });
    expect(within(dialog).queryByRole('link', { name: 'View user profile' })).toBeNull();
    expect(within(dialog).getByRole('img', { name: 'No check-in history' }).tagName).toBe('SPAN');
    expect(within(dialog).getByText('Student at Uni X')).toBeInTheDocument();
    expect(within(dialog).getByText('1–3 years of cloud experience')).toBeInTheDocument();
    const linkedin = within(dialog).getByRole('link', { name: /LinkedIn/ });
    expect(linkedin).toHaveAttribute('href', 'https://www.linkedin.com/in/minh');
    expect(linkedin).toHaveAttribute('target', '_blank');
    expect(linkedin).toHaveAttribute('rel', 'noopener noreferrer');
    const facebook = within(dialog).getByRole('link', { name: /Facebook/ });
    expect(facebook).toHaveAttribute('rel', 'noopener noreferrer');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Applicant profile' })).toBeNull());

    fireEvent.click(screen.getByRole('button', { name: 'More filters' }));
    fireEvent.change(screen.getByLabelText('Occupation'), { target: { value: 'student' } });
    await waitFor(() => expect(urls.some((url) => url.includes('occupation_status=student'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Profile links'), { target: { value: 'true' } });
    await waitFor(() => expect(urls.some((url) => url.includes('has_links=true'))).toBe(true));
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'links_first' } });
    await waitFor(() => expect(urls.some((url) => url.includes('sort=links_first'))).toBe(true));
  });
});
