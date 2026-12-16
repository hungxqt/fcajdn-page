import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminSponsorsPage } from './AdminSponsorsPage';
import type { AdminSponsorView } from '../../types/api';

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });
}

function makeSponsor(overrides: Partial<AdminSponsorView> = {}): AdminSponsorView {
  return {
    id: 'sp-1',
    name: 'Cloud Co',
    description: 'Cloud training partner',
    website_url: 'https://cloud.example.com',
    promo_url: 'https://cloud.example.com/credits',
    promo_label: 'Claim credits',
    logo_url: null,
    logo_width: null,
    logo_height: null,
    status: 'active',
    is_community_partner: true,
    community_partner_tier: 'principal',
    community_display_order: 1,
    logo_version: 0,
    attached_events_count: 2,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    archived_at: null,
    ...overrides,
  };
}

describe('AdminSponsorsPage', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin-sponsors');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('searches from page two with Enter, retries the same filters, and clears them', async () => {
    const user = userEvent.setup();
    let failSearch = true;
    const list = vi.fn((params: URLSearchParams) => {
      if (params.has('q') && failSearch) {
        failSearch = false;
        return jsonResponse({ description: 'Catalog unavailable' }, 400);
      }
      const empty = params.has('q');
      return jsonResponse({
        data: empty ? [] : [makeSponsor()],
        meta: { page: Number(params.get('page') ?? '1'), page_size: 12, total_items: empty ? 0 : 13, total_pages: empty ? 0 : 2 },
      });
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      list(new URL(String(input), 'https://example.test').searchParams));
    render(<MemoryRouter initialEntries={['/admin/sponsors?page=2&status=active']}><AdminSponsorsPage /></MemoryRouter>);
    await screen.findByText('Cloud Co');
    expect(list.mock.lastCall?.[0].get('page')).toBe('2');
    expect(screen.getByText('1 filter applied')).toBeInTheDocument();

    await user.type(screen.getByRole('searchbox', { name: 'Search sponsors' }), 'missing{Enter}');
    await user.click(await screen.findByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('No sponsors match your filters')).toBeVisible();
    expect(list.mock.lastCall?.[0].get('page')).toBe('1');
    expect(list.mock.lastCall?.[0].get('q')).toBe('missing');
    expect(screen.getByText('2 filters applied')).toBeInTheDocument();
    await user.click(within(screen.getByRole('search')).getByRole('button', { name: /^Clear/i }));
    expect(await screen.findByText('Cloud Co')).toBeVisible();
    expect(screen.getByText('0 filters applied')).toBeInTheDocument();
  });

  it('hides previous sponsor actions during a page failure and ignores a retry that resolves after Back', async () => {
    let fail: (response: Response) => void = () => {};
    let completeRetry: (response: Response) => void = () => {};
    const delayedFailure = new Promise<Response>((resolve) => { fail = resolve; });
    const delayedRetry = new Promise<Response>((resolve) => { completeRetry = resolve; });
    const catalogPage = (page: number) => jsonResponse({
      data: [makeSponsor({ name: 'Sponsor page ' + page })],
      meta: { page, page_size: 12, total_items: 13, total_pages: 2 },
    });
    let pageTwoAttempts = 0;
    const list = vi.fn(async (params: URLSearchParams) => {
      const page = Number(params.get('page'));
      if (page !== 2) return catalogPage(page);
      pageTwoAttempts += 1;
      return pageTwoAttempts === 1 ? delayedFailure : delayedRetry;
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      list(new URL(String(input), 'https://example.test').searchParams));
    const router = createMemoryRouter([{
      path: '/admin/sponsors', element: <AdminSponsorsPage />,
    }], { initialEntries: ['/admin/sponsors?status=active'] });
    const user = userEvent.setup();
    render(<RouterProvider router={router} />);
    expect(await screen.findByRole('heading', { name: 'Sponsor page 1' })).toBeVisible();
    const [, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    const heading = screen.getByRole('heading', { name: 'Sponsors & Partners' });
    await user.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(screen.getByRole('group', { name: 'Top pagination, page 2 of 2' })).toHaveFocus();
    expect(await screen.findByText('Loading sponsor catalog...')).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await act(() => fail(jsonResponse({}, 400)));
    const retry = await screen.findByRole('button', { name: 'Retry' });
    expect(screen.queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
    await user.click(retry);
    expect(heading).toHaveFocus();
    await waitFor(() => expect(pageTwoAttempts).toBe(2));
    expect(list.mock.lastCall?.[0].get('page')).toBe('2');
    expect(list.mock.lastCall?.[0].get('status')).toBe('active');

    await act(() => router.navigate(-1));
    await act(() => completeRetry(catalogPage(2)));
    expect(await screen.findByRole('heading', { name: 'Sponsor page 1' })).toBeVisible();
    expect(screen.queryByRole('heading', { name: 'Sponsor page 2' })).not.toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Top pagination, page 1 of 2' })).toBeVisible();
  });

  it('validates the website and counts a Unicode summary using the API limit', async () => {
    const post = vi.fn();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'POST') {
        post(JSON.parse(String(init.body)));
        return jsonResponse(makeSponsor(), 201);
      }
      return jsonResponse({ data: [makeSponsor()], meta: { page: 1, page_size: 12, total_items: 1, total_pages: 1 } });
    });
    render(<MemoryRouter><AdminSponsorsPage /></MemoryRouter>);
    await screen.findByText('Cloud Co');
    fireEvent.click(screen.getByRole('button', { name: /Add sponsor/i }));
    const dialog = within(screen.getByRole('dialog'));
    fireEvent.change(dialog.getByLabelText(/Sponsor or partner name/i), { target: { value: 'Cloud Co' } });
    const summary = dialog.getByLabelText(/Short summary/);
    const website = dialog.getByLabelText(/Website URL/);
    expect(website).toHaveAccessibleDescription('Example: https://example.com');
    fireEvent.change(website, { target: { value: 'http://example.com' } });
    fireEvent.blur(website);
    expect(website).toHaveAttribute('aria-invalid', 'true');
    fireEvent.change(website, { target: { value: 'https://example.com' } });
    const atLimit = '😀'.repeat(600);
    fireEvent.change(summary, { target: { value: atLimit + 'x' } });
    expect(dialog.getByText('601 / 600 characters')).toBeVisible();
    fireEvent.click(dialog.getByRole('button', { name: 'Create sponsor' }));
    expect(dialog.getByText('Description must be no more than 600 characters.')).toBeVisible();
    expect(post).not.toHaveBeenCalled();

    fireEvent.change(summary, { target: { value: atLimit } });
    expect(dialog.getByText('600 / 600 characters')).toBeVisible();
    fireEvent.click(dialog.getByRole('button', { name: 'Create sponsor' }));
    await waitFor(() => expect(post).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      description: atLimit, website_url: 'https://example.com',
    })));
  });

  it('creates sponsors, validates promo pairs, rejects SVG logos locally, handles 412 If-Match conflicts, and archives via ConfirmDialog', async () => {
    let sponsors: AdminSponsorView[] = [makeSponsor()];
    let uploadedIfMatch: string | null = null;
    let createPayload: Record<string, unknown> | null = null;
    let firstUploadAttempt = true;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';

      if (url.startsWith('/api/v1/admin/sponsors?') || url === '/api/v1/admin/sponsors') {
        if (method === 'GET') {
          return Promise.resolve(
            jsonResponse({
              data: sponsors,
              meta: { page: 1, page_size: 12, total_items: sponsors.length, total_pages: 1 },
            }),
          );
        }
        if (method === 'POST') {
          createPayload = JSON.parse(String(init?.body)) as Record<string, unknown>;
          const created = makeSponsor({
            id: 'sp-new',
            name: String(createPayload.name),
            description: null,
            is_community_partner: false,
            community_partner_tier: null,
            attached_events_count: 0,
          });
          sponsors = [created, ...sponsors];
          return Promise.resolve(jsonResponse(created, 201, { ETag: '"v0"' }));
        }
      }

      if (url === '/api/v1/admin/sponsors/sp-1' && method === 'GET') {
        const refreshed = makeSponsor({ logo_version: 2 });
        sponsors = sponsors.map((s) => (s.id === 'sp-1' ? refreshed : s));
        return Promise.resolve(jsonResponse(refreshed, 200, { ETag: '"v2"' }));
      }

      if (url === '/api/v1/admin/sponsors/sp-1/logo' && method === 'PUT') {
        const hdrs = init?.headers as Record<string, string> | undefined;
        uploadedIfMatch = hdrs?.['If-Match'] ?? hdrs?.['if-match'] ?? null;
        if (firstUploadAttempt) {
          firstUploadAttempt = false;
          return Promise.resolve(
            jsonResponse({ error: 'precondition_failed', description: 'Mismatch' }, 412),
          );
        }
        const updated = makeSponsor({
          logo_version: 3,
          logo_url: '/api/v1/sponsors/sp-1/logo/l-3',
          logo_width: 256,
          logo_height: 128,
        });
        sponsors = sponsors.map((s) => (s.id === 'sp-1' ? updated : s));
        return Promise.resolve(jsonResponse(updated, 200, { ETag: '"v3"' }));
      }

      if (url === '/api/v1/admin/sponsors/sp-1' && method === 'PATCH') {
        const patch = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const updated = makeSponsor({
          status: patch.status === 'archived' ? 'archived' : 'active',
          archived_at: patch.status === 'archived' ? '2026-12-05T00:00:00Z' : null,
        });
        sponsors = sponsors.map((s) => (s.id === 'sp-1' ? updated : s));
        return Promise.resolve(jsonResponse(updated, 200));
      }

      return Promise.resolve(jsonResponse({ error: 'not_found' }, 404));
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/sponsors']}>
        <AdminSponsorsPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Cloud Co')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // 1. Create modal validates incomplete promo pair, then submits valid sponsor.
    fireEvent.click(screen.getByRole('button', { name: /Add sponsor/i }));
    fireEvent.change(screen.getByLabelText(/Sponsor or partner name/i), {
      target: { value: 'New Partner' },
    });
    fireEvent.change(screen.getByLabelText(/Promo CTA label/i), {
      target: { value: 'Offer' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Create sponsor' }));
    expect(await screen.findByText(/Enter an https:\/\/ promo URL/i)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Promo CTA label/i), { target: { value: '' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create sponsor' }));
    await waitFor(() => {
      expect(createPayload).toMatchObject({ name: 'New Partner' });
    });
    expect(await screen.findByText(/Added sponsor "New Partner"/i)).toBeInTheDocument();

    // 2. Logo modal rejects SVG locally without calling PUT, then handles 412 reload + retry upload.
    const logoBtns = screen.getAllByRole('button', { name: /Upload logo/i });
    fireEvent.click(logoBtns[logoBtns.length - 1]);

    const logoDialog = screen.getByRole('dialog');
    const fileInput = within(logoDialog).getByLabelText(
      /Select PNG, JPEG, or WebP logo/i,
    ) as HTMLInputElement;
    const svgFile = new File(['<svg/>'], 'bad.svg', { type: 'image/svg+xml' });
    fireEvent.change(fileInput, { target: { files: [svgFile] } });
    expect(await screen.findByText(/SVG images are not supported/i)).toBeInTheDocument();

    const pngFile = new File([new Uint8Array([137, 80, 78, 71])], 'good.png', {
      type: 'image/png',
    });
    fireEvent.change(fileInput, { target: { files: [pngFile] } });
    fireEvent.click(within(logoDialog).getByRole('button', { name: 'Upload logo' }));

    expect(await screen.findByText(/changed elsewhere/i)).toBeInTheDocument();
    expect(uploadedIfMatch).toBe('"v0"');

    fireEvent.click(within(logoDialog).getByRole('button', { name: /Reload latest version/i }));
    await waitFor(() => {
      expect(within(logoDialog).getByText('Version v2')).toBeInTheDocument();
    });

    fireEvent.click(within(logoDialog).getByRole('button', { name: 'Upload logo' }));
    await waitFor(() => {
      expect(uploadedIfMatch).toBe('"v2"');
    });
    expect(await screen.findByText(/Uploaded logo for "Cloud Co"/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));

    // 3. Archive triggers ConfirmDialog and submits PATCH status='archived'.
    const archiveBtns = screen.getAllByRole('button', { name: 'Archive' });
    fireEvent.click(archiveBtns[archiveBtns.length - 1]);
    expect(await screen.findByRole('dialog', { name: /Archive "Cloud Co"\?/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Archive sponsor' }));
    expect(await screen.findByText(/Archived "Cloud Co"/i)).toBeInTheDocument();
  });
});
