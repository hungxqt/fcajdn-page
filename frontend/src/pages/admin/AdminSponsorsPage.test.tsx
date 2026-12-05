import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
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
