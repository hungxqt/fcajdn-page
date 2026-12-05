import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminEventSponsorsTab } from './AdminEventSponsorsTab';
import type { AdminEventSponsorView, AdminEventView, AdminSponsorView } from '../../types/api';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeEvent(status: AdminEventView['status'] = 'published'): AdminEventView {
  return {
    id: 'ev-1',
    title: 'Da Nang Cloud Meetup',
    status,
  } as unknown as AdminEventView;
}

function makeCatalogSponsor(id: string, name: string): AdminSponsorView {
  return {
    id,
    name,
    description: null,
    website_url: 'https://example.com',
    promo_url: null,
    promo_label: null,
    logo_url: null,
    logo_width: null,
    logo_height: null,
    status: 'active',
    is_community_partner: false,
    community_partner_tier: null,
    community_display_order: 0,
    logo_version: 0,
    attached_events_count: 1,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    archived_at: null,
  };
}

function makeAttachment(
  id: string,
  name: string,
  tier: AdminEventSponsorView['tier'] = 'gold',
  displayOrder = 0,
  isVisible = true,
): AdminEventSponsorView {
  return {
    id,
    tier,
    display_order: displayOrder,
    is_visible: isVisible,
    custom_note: null,
    promo_url: null,
    promo_label: null,
    override_promo_url: null,
    override_promo_label: null,
    sponsor_status: 'active',
    sponsor: {
      id: `sp-${id}`,
      name,
      description: null,
      website_url: 'https://example.com',
      promo_url: null,
      promo_label: null,
      logo_url: null,
      logo_width: null,
      logo_height: null,
    },
  };
}

describe('AdminEventSponsorsTab', () => {
  beforeEach(() => {
    setCsrfToken('csrf-event-sponsors');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('attaches sponsors, reorders with keyboard buttons, toggles visibility, and detaches cleanly', async () => {
    let attachments: AdminEventSponsorView[] = [
      makeAttachment('att-1', 'Alpha Gold', 'gold', 0, true),
      makeAttachment('att-2', 'Beta Gold', 'gold', 1, true),
    ];
    let reorderItems: Array<{ attachment_id: string; display_order: number }> | null = null;
    let detachedId: string | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';

      if (url === '/api/v1/admin/events/ev-1/sponsors' && method === 'GET') {
        return Promise.resolve(jsonResponse({ data: attachments }));
      }
      if (url.startsWith('/api/v1/admin/sponsors') && method === 'GET') {
        return Promise.resolve(
          jsonResponse({
            data: [makeCatalogSponsor('sp-3', 'Gamma Platinum')],
            meta: { page: 1, page_size: 50, total_items: 1, total_pages: 1 },
          }),
        );
      }
      if (url === '/api/v1/admin/events/ev-1/sponsors' && method === 'POST') {
        const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const created = makeAttachment('att-3', 'Gamma Platinum', body.tier as 'platinum', 0, true);
        attachments = [...attachments, created];
        return Promise.resolve(jsonResponse(created, 201));
      }
      if (url === '/api/v1/admin/events/ev-1/sponsors/order' && method === 'PUT') {
        const body = JSON.parse(String(init?.body)) as {
          items: Array<{ attachment_id: string; display_order: number }>;
        };
        reorderItems = body.items;
        attachments = attachments.map((row) => {
          const found = body.items.find((it) => it.attachment_id === row.id);
          return found ? { ...row, display_order: found.display_order } : row;
        });
        return Promise.resolve(jsonResponse({ data: attachments }));
      }
      if (url === '/api/v1/admin/events/ev-1/sponsors/att-1' && method === 'PATCH') {
        attachments = attachments.map((row) =>
          row.id === 'att-1' ? { ...row, is_visible: false } : row,
        );
        return Promise.resolve(
          jsonResponse(attachments.find((row) => row.id === 'att-1')),
        );
      }
      if (url === '/api/v1/admin/events/ev-1/sponsors/att-2' && method === 'DELETE') {
        detachedId = 'att-2';
        attachments = attachments.filter((row) => row.id !== 'att-2');
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      return Promise.resolve(jsonResponse({ error: 'not_found' }, 404));
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventSponsorsTab event={makeEvent('published')} isGlobalAdmin />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Alpha Gold')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // 1. Reorder Beta Gold up before Alpha Gold and verify WCAG 44px touch classes + live announcement.
    const moveUpBeta = screen.getByRole('button', { name: 'Move Beta Gold up' });
    expect(moveUpBeta.className).toContain('min-h-[44px]');
    expect(moveUpBeta.className).toContain('min-w-[44px]');
    fireEvent.click(moveUpBeta);

    await waitFor(() => {
      expect(reorderItems).toEqual([
        { attachment_id: 'att-2', display_order: 0 },
        { attachment_id: 'att-1', display_order: 1 },
      ]);
    });
    expect(screen.getByRole('status')).toHaveTextContent('Moved Beta Gold up');

    // 2. Toggle visibility on Alpha Gold.
    fireEvent.click(screen.getByRole('button', { name: /Hide Alpha Gold from public view/i }));
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: /Show Alpha Gold in public view/i }),
      ).toHaveAttribute('aria-pressed', 'false');
    });

    // 3. Attach Gamma Platinum from active catalog picker modal.
    fireEvent.click(screen.getByRole('button', { name: 'Attach sponsor' }));
    await screen.findByRole('option', { name: 'Gamma Platinum' });
    fireEvent.change(screen.getByRole('combobox', { name: /Catalog sponsor/i }), {
      target: { value: 'sp-3' },
    });
    fireEvent.change(screen.getByLabelText(/Sponsorship tier/i), {
      target: { value: 'platinum' },
    });
    const submitBtns = screen.getAllByRole('button', { name: 'Attach sponsor' });
    fireEvent.click(submitBtns[submitBtns.length - 1]);
    expect(await screen.findByRole('heading', { name: 'Platinum Sponsors' })).toBeInTheDocument();
    expect(screen.getByText('Gamma Platinum')).toBeInTheDocument();

    // 4. Detach Beta Gold via ConfirmDialog.
    fireEvent.click(screen.getByRole('button', { name: 'Detach Beta Gold' }));
    expect(
      await screen.findByRole('dialog', { name: /Detach "Beta Gold" from this event\?/i }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Detach sponsor' }));
    await waitFor(() => {
      expect(detachedId).toBe('att-2');
    });
  });

  it('locks sponsor mutations on cancelled events and shows co-organizer notice when non-admin', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      jsonResponse({ data: [makeAttachment('att-1', 'Frozen Sponsor', 'gold', 0, true)] }),
    );

    render(
      <MemoryRouter>
        <AdminEventSponsorsTab event={makeEvent('cancelled')} isGlobalAdmin={false} />
      </MemoryRouter>,
    );

    expect(await screen.findByText(/This event is cancelled/i)).toBeInTheDocument();
    expect(screen.getByText(/assigned co-organizer/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Attach sponsor' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Detach Frozen Sponsor' })).toBeDisabled();
  });
});
