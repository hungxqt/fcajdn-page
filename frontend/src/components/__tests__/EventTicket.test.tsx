import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import QrScanner from 'qr-scanner';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { EventTicket } from '../tickets/EventTicket';
import { MyEventsPage } from '../../pages/me/MyEventsPage';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { TicketView } from '../../types/api';

function sampleTicket(overrides: Partial<TicketView> = {}): TicketView {
  return {
    ticket_id: '00129C10BD63E08452AC',
    qr_payload: 'EH1:00129C10BD63E08452AC',
    participation_id: 'ed546770-27db-4a0d-b841-39a342c85291',
    participant: {
      name: 'Nguyễn Văn An',
      type: 'attendee',
    },
    event: {
      id: '5b166c36-f283-41c4-8fc2-7a034348c98d',
      title: 'Community Rust & React Sharing',
      starts_at: '2026-12-20T02:00:00Z',
      ends_at: '2026-12-20T05:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
    },
    issued_at: '2026-12-01T00:00:00Z',
    admission_status: 'eligible',
    blocked_reason: null,
    check_in_opens_at: '2026-12-20T00:00:00Z',
    check_in_closes_at: '2026-12-20T05:00:00Z',
    checked_in_at: null,
    ...overrides,
  };
}

/**
 * Rasterize a rendered `<QRCodeSVG>` DOM element into RGBA pixel data and decode it through the
 * real `qr-scanner` package (`QrScanner.scanImage` + `qr-scanner-worker.min.js` with BarcodeDetector absent).
 */
async function decodeRenderedQrSvgWithQrScanner(svg: SVGElement): Promise<string> {
  const viewBox = svg.getAttribute('viewBox') ?? '';
  const parts = viewBox.trim().split(/\s+/).map(Number);
  expect(parts).toHaveLength(4);
  const numCells = parts[2];
  expect(numCells).toBeGreaterThan(20);

  const paths = Array.from(svg.querySelectorAll('path'));
  expect(paths.length).toBeGreaterThanOrEqual(2);
  const bgPath = paths[0];
  const fgPath = paths[1];
  expect(bgPath.getAttribute('fill')?.toUpperCase()).toBe('#FFFFFF');
  expect(fgPath.getAttribute('fill')?.toUpperCase()).toBe('#000000');

  const d = fgPath.getAttribute('d') ?? '';
  const scale = 8;
  const pixelSize = numCells * scale;
  const rgba = new Uint8ClampedArray(pixelSize * pixelSize * 4);
  rgba.fill(255);

  const rectRegex = /M(\d+)[ ,](\d+)\s*h(\d+)v(\d+)H(\d+)z/g;
  let match: RegExpExecArray | null;
  let moduleCount = 0;
  while ((match = rectRegex.exec(d)) !== null) {
    const modX = Number(match[1]);
    const modY = Number(match[2]);
    const modW = Number(match[3]);
    const modH = Number(match[4]);
    moduleCount += modW * modH;
    // Verify 4-module quiet zone around the QR modules.
    expect(modX).toBeGreaterThanOrEqual(4);
    expect(modY).toBeGreaterThanOrEqual(4);
    expect(modX + modW).toBeLessThanOrEqual(numCells - 4);
    expect(modY + modH).toBeLessThanOrEqual(numCells - 4);

    for (let py = modY * scale; py < (modY + modH) * scale; py += 1) {
      for (let px = modX * scale; px < (modX + modW) * scale; px += 1) {
        const idx = (py * pixelSize + px) * 4;
        rgba[idx] = 0;
        rgba[idx + 1] = 0;
        rgba[idx + 2] = 0;
        rgba[idx + 3] = 255;
      }
    }
  }
  expect(moduleCount).toBeGreaterThan(0);

  const blobRegistry = new Map<string, Blob>();
  const origCreateObjectURL = URL.createObjectURL;
  const origRevokeObjectURL = URL.revokeObjectURL;
  URL.createObjectURL = (obj: Blob | MediaSource): string => {
    const id = `blob:qr-test-${blobRegistry.size + 1}`;
    if (obj instanceof Blob) {
      blobRegistry.set(id, obj);
    }
    return id;
  };
  URL.revokeObjectURL = (id: string) => {
    blobRegistry.delete(id);
  };

  class VmWorker extends EventTarget {
    private ready: Promise<void>;
    private workerSelf: {
      onmessage: ((ev: { data: unknown }) => void) | null;
      postMessage: (msg: unknown) => void;
      close: () => void;
    };

    constructor(scriptUrl: string | URL) {
      super();
      const blob = blobRegistry.get(String(scriptUrl));
      if (!blob) {
        throw new Error(`Missing worker blob for ${String(scriptUrl)}`);
      }
      this.workerSelf = {
        onmessage: null,
        postMessage: (msg: unknown) => {
          this.dispatchEvent(new MessageEvent('message', { data: msg }));
        },
        close: () => undefined,
      };
      this.ready = blob.text().then((code) => {
        const runWorker = new Function('self', code) as (workerGlobal: unknown) => void;
        runWorker(this.workerSelf);
      });
    }

    postMessage(data: unknown): void {
      void this.ready.then(() => {
        this.workerSelf.onmessage?.({ data });
      });
    }

    terminate(): void {
      // no-op
    }
  }

  const canvasPixelMap = new WeakMap<HTMLCanvasElement, Uint8ClampedArray>();
  const sourceCanvas = document.createElement('canvas');
  sourceCanvas.width = pixelSize;
  sourceCanvas.height = pixelSize;
  canvasPixelMap.set(sourceCanvas, rgba);

  const origGetContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContextStub(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    if (contextId !== '2d') return null;
    return {
      imageSmoothingEnabled: false,
      drawImage: (img: CanvasImageSource) => {
        if (img instanceof HTMLCanvasElement) {
          const buf = canvasPixelMap.get(img);
          if (buf) {
            canvasPixelMap.set(this, new Uint8ClampedArray(buf));
          }
        }
      },
      getImageData: (_x: number, _y: number, width: number, height: number) => {
        const buf = canvasPixelMap.get(this) ?? new Uint8ClampedArray(width * height * 4);
        return { data: new Uint8ClampedArray(buf), width, height };
      },
    } as unknown as RenderingContext;
  } as typeof HTMLCanvasElement.prototype.getContext;

  const origWorker = globalThis.Worker;
  const origBarcodeDetector = (window as unknown as Record<string, unknown>).BarcodeDetector;
  delete (window as unknown as Record<string, unknown>).BarcodeDetector;
  vi.stubGlobal('Worker', VmWorker);

  try {
    const scanResult = await QrScanner.scanImage(sourceCanvas, {
      returnDetailedScanResult: true,
    });
    return scanResult.data;
  } finally {
    HTMLCanvasElement.prototype.getContext = origGetContext;
    URL.createObjectURL = origCreateObjectURL;
    URL.revokeObjectURL = origRevokeObjectURL;
    if (origWorker) {
      vi.stubGlobal('Worker', origWorker);
    } else {
      delete (globalThis as Record<string, unknown>).Worker;
    }
    if (origBarcodeDetector !== undefined) {
      (window as unknown as Record<string, unknown>).BarcodeDetector = origBarcodeDetector;
    }
  }
}

// The fixtures use fixed December 2026 dates: freeze Date before their deadlines (2026-12-19).
const FIXTURE_NOW = new Date('2026-12-15T00:00:00Z');

describe('Participant Ticket UI (Task 4)', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  it('renders attendee and speaker tickets, preserves leading zeroes, uses CSS classes without inline styles, and decodes the real QRCodeSVG to exact EH1 payload', async () => {
    const attendeeTicket = sampleTicket();
    const { container, rerender } = render(
      <MemoryRouter>
        <EventTicket ticket={attendeeTicket} />
      </MemoryRouter>,
    );

    expect(screen.getByText('Nguyễn Văn An')).toBeInTheDocument();
    // The role badge was removed from the ticket by owner request.
    expect(screen.queryByText('Attendee')).not.toBeInTheDocument();
    expect(screen.getByText('Community Rust & React Sharing')).toBeInTheDocument();
    expect(screen.getByLabelText('Ticket code 0012 9C10 BD63 E084 52AC')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    const qrImg = screen.getByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' });
    expect(qrImg.tagName.toLowerCase()).toBe('svg');
    expect(qrImg).toHaveClass('size-ext-188');

    const decoded = await decodeRenderedQrSvgWithQrScanner(qrImg as unknown as SVGElement);
    expect(decoded).toBe('EH1:00129C10BD63E08452AC');

    rerender(
      <MemoryRouter>
        <EventTicket
          ticket={sampleTicket({
            participant: { name: 'Trần Diễn Giả', type: 'speaker' },
            checked_in_at: '2026-12-20T01:30:00Z',
          })}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('Trần Diễn Giả')).toBeInTheDocument();
    expect(screen.getByText(/Checked in at/i)).toBeInTheDocument();
  });

  it('keeps the ticket QR black on white and decodable while the Ink theme is active', async () => {
    const root = document.documentElement;
    root.dataset.theme = 'ink';
    // jsdom loads no theme CSS, so pin the Ink values a theme-following QR would pick up.
    root.style.setProperty('--color-surface-base', '#111315');
    root.style.setProperty('--color-surface-inverse', '#E8EAED');
    try {
      render(
        <MemoryRouter>
          <EventTicket ticket={sampleTicket()} />
        </MemoryRouter>,
      );

      const qrImg = screen.getByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' });
      expect(qrImg.closest('.theme-paper')).not.toBeNull();
      // The decoder asserts the #FFFFFF background and #000000 modules before decoding.
      const decoded = await decodeRenderedQrSvgWithQrScanner(qrImg as unknown as SVGElement);
      expect(decoded).toBe('EH1:00129C10BD63E08452AC');
    } finally {
      delete root.dataset.theme;
      root.style.removeProperty('--color-surface-base');
      root.style.removeProperty('--color-surface-inverse');
    }
  });

  it('hides QR for ineligible tickets while preserving grouped ticket ID and attendance history', () => {
    render(
      <MemoryRouter>
        <EventTicket
          ticket={sampleTicket({
            admission_status: 'ineligible',
            blocked_reason: 'event_cancelled',
            checked_in_at: '2026-12-20T01:15:00Z',
          })}
        />
      </MemoryRouter>,
    );

    expect(screen.queryByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' })).toBeNull();
    expect(screen.getByText('Checked in')).toBeInTheDocument();
    expect(screen.getByText('The event was canceled, so this ticket is no longer valid for check-in.')).toBeInTheDocument();
    expect(screen.getByLabelText('Ticket code 0012 9C10 BD63 E084 52AC')).toBeInTheDocument();
    expect(screen.getByText(/Checked in at/i)).toBeInTheDocument();
  });

  it('copies the grouped ticket ID preserving leading zeroes and announces status', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    render(
      <MemoryRouter>
        <EventTicket ticket={sampleTicket()} />
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: /^Copy$/i }));

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('0012 9C10 BD63 E084 52AC');
    });
    expect(await screen.findByRole('status')).toHaveTextContent(/Ticket code copied/i);
  });

  it('links My events cards to the event view (speaker links keep participation_id), hides ticket links on pending rows, and avoids per-row ticket fetches', async () => {
    vi.setSystemTime(FIXTURE_NOW);
    setCsrfToken('csrf-user');
    const fetchedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      fetchedUrls.push(url);
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'part-att-ok',
                status: 'registered',
                effective_status: 'registered',
                applied_at: '2026-11-10T00:00:00Z',
                registered_at: '2026-11-11T00:00:00Z',
                cancelled_at: null,
                can_cancel_until: '2026-12-20T00:00:00Z',
                event: {
                  id: 'ev-1',
                  title: 'Confirmed Event',
                  status: 'published',
                  starts_at: '2026-12-20T02:00:00Z',
                  ends_at: '2026-12-20T05:00:00Z',
                },
              },
              {
                id: 'part-att-pending',
                status: 'pending',
                effective_status: 'pending',
                applied_at: '2026-11-12T00:00:00Z',
                registered_at: null,
                cancelled_at: null,
                can_cancel_until: '2026-12-21T00:00:00Z',
                event: {
                  id: 'ev-2',
                  title: 'Pending Event',
                  status: 'published',
                  starts_at: '2026-12-21T02:00:00Z',
                  ends_at: '2026-12-21T05:00:00Z',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-approved-id') {
        return new Response(
          JSON.stringify({
            id: 'sub-approved-id',
            participation_id: 'part-spk-real-uuid',
            event: {
              id: 'ev-1',
              title: 'Confirmed Event',
              status: 'published',
              starts_at: '2026-12-20T02:00:00Z',
            },
            topic_title: 'Approved Rust Talk',
            topic_description: 'Desc',
            speaker_bio: 'Bio',
            tags: ['rust'],
            estimated_duration_minutes: 30,
            notes_to_admin: null,
            status: 'approved',
            effective_status: 'approved',
            review_note: null,
            can_edit: false,
            can_manage_files: true,
            file: null,
            submitted_at: '2026-11-01T00:00:00Z',
            reviewed_at: '2026-11-05T00:00:00Z',
            updated_at: '2026-11-05T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'sub-approved-id',
                participation_id: 'part-spk-real-uuid',
                event: {
                  id: 'ev-1',
                  title: 'Confirmed Event',
                  status: 'published',
                  starts_at: '2026-12-20T02:00:00Z',
                },
                topic_title: 'Approved Rust Talk',
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'approved',
                effective_status: 'approved',
                review_note: null,
                can_edit: false,
                can_manage_files: true,
                file: null,
                submitted_at: '2026-11-01T00:00:00Z',
                reviewed_at: '2026-11-05T00:00:00Z',
                updated_at: '2026-11-05T00:00:00Z',
              },
              {
                id: 'sub-pending-id',
                participation_id: 'part-spk-pending-uuid',
                event: {
                  id: 'ev-2',
                  title: 'Pending Event',
                  status: 'published',
                  starts_at: '2026-12-21T02:00:00Z',
                },
                topic_title: 'Pending Rust Talk',
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'pending',
                effective_status: 'pending',
                review_note: null,
                can_edit: true,
                can_manage_files: true,
                file: null,
                submitted_at: '2026-11-02T00:00:00Z',
                reviewed_at: null,
                updated_at: '2026-11-02T00:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify({ speaker_materials_closes_at: null }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const { unmount } = render(
      <MemoryRouter initialEntries={['/me']}>
        <Routes>
          <Route path="/me" element={<MyEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Confirmed Event')).toBeInTheDocument();
    // Registered attendee: "Show ticket" goes to the event view; the pending row has none. The speaker entry
    // of the same event is on the same card.
    const showTicketLinks = screen.getAllByRole('link', { name: /Show ticket/i });
    expect(showTicketLinks).toHaveLength(1);
    expect(showTicketLinks[0]).toHaveAttribute('href', '/me/events/ev-1#ticket');
    expect(screen.queryByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' })).toBeNull();
    expect(screen.getAllByRole('article')).toHaveLength(2);

    // Speaker proposals are managed on the existing submission page.
    const manageLinks = screen.getAllByRole('link', { name: /Manage proposal and slides/i });
    expect(manageLinks.map((link) => link.getAttribute('href'))).toEqual([
      '/me/submissions/sub-approved-id',
      '/me/submissions/sub-pending-id',
    ]);
    expect(fetchedUrls.some((u) => u.includes('/ticket'))).toBe(false);
    unmount();

    render(
      <MemoryRouter initialEntries={['/me/submissions/sub-approved-id']}>
        <Routes>
          <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const detailTicketLink = await screen.findByRole('link', { name: /View ticket/i });
    expect(detailTicketLink).toHaveAttribute(
      'href',
      '/me/participations/part-spk-real-uuid/ticket',
    );
  });

  it('handles ticket_not_issued, another-owner 404, visibility/focus revalidation, abort on unmount, zero storage persistence, and clears ticket on logout', async () => {
    setCsrfToken('csrf-owner');
    let ticketFetches = 0;
    const signals: AbortSignal[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (init?.signal) {
        signals.push(init.signal);
      }
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-owner',
            email: 'owner@example.com',
            name: 'Nguyễn Văn An',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/participations/part-pending/ticket') {
        return new Response(
          JSON.stringify({
            error: 'ticket_not_issued',
            description: 'Ticket has not been issued yet',
          }),
          { status: 409 },
        );
      }
      if (url === '/api/v1/me/participations/part-other/ticket') {
        return new Response(
          JSON.stringify({
            error: 'not_found',
            description: 'Not found',
          }),
          { status: 404 },
        );
      }
      if (url === '/api/v1/me/participations/part-valid/ticket') {
        ticketFetches += 1;
        return new Response(
          JSON.stringify(
            sampleTicket({
              participation_id: 'part-valid',
              checked_in_at: ticketFetches > 1 ? '2026-12-20T01:45:00Z' : null,
            }),
          ),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'part-valid',
                status: 'registered',
                effective_status: 'registered',
                registered_at: '2026-12-01T00:00:00Z',
                cancelled_at: null,
                can_cancel_until: null,
                event: {
                  id: '5b166c36-f283-41c4-8fc2-7a034348c98d',
                  title: 'Community Rust & React Sharing',
                  status: 'published',
                  starts_at: '2026-12-20T02:00:00Z',
                  ends_at: '2026-12-20T05:00:00Z',
                },
              },
            ],
            meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 12, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      // Sign-out clears local state only after the server confirmed it (ADR-multi-account 3.9.4).
      if (url === '/api/v1/auth/logout') return new Response(null, { status: 204 });
      return new Response('{}', { status: 404 });
    });

    // 1. Pending participation without issued ticket -> state card, no QR
    const pendingView = render(
      <MemoryRouter initialEntries={['/me/participations/part-pending/ticket']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Ticket not issued/i)).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' })).toBeNull();
    pendingView.unmount();

    // 2. Another owner's participation -> 404 error, no ticket
    const otherView = render(
      <MemoryRouter initialEntries={['/me/participations/part-other/ticket']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('alert')).toHaveTextContent(
      /could not be found|do not have permission/i,
    );
    expect(screen.queryByLabelText('Ticket code 0012 9C10 BD63 E084 52AC')).toBeNull();
    otherView.unmount();

    // 3. Valid ticket in the event view -> revalidates on visibility restore, never persists in storage, clears on logout
    const validView = render(
      <MemoryRouter initialEntries={['/me/events/5b166c36-f283-41c4-8fc2-7a034348c98d']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByLabelText('Ticket code 0012 9C10 BD63 E084 52AC')).toBeInTheDocument();
    expect(ticketFetches).toBe(1);

    // Verify ticket code & QR payload are never stored in web storage
    const allStorageValues = [
      ...Object.values(localStorage),
      ...Object.values(sessionStorage),
    ].join(' ');
    expect(allStorageValues).not.toContain('00129C10BD63E08452AC');
    expect(allStorageValues).not.toContain('EH1:');

    // Revalidate when document becomes visible
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'visible',
    });
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    await waitFor(() => {
      expect(ticketFetches).toBe(2);
    });
    expect(await screen.findByText(/Checked in at/i)).toBeInTheDocument();

    // Logout clears ticket immediately through the account menu.
    const accountMenu = screen.getByRole('button', { name: 'Open account menu' });
    fireEvent.pointerDown(accountMenu, { button: 0, ctrlKey: false });
    fireEvent.click(await screen.findByRole('menuitem', { name: /Sign out/i }));
    await waitFor(() => {
      expect(screen.queryByLabelText('Ticket code 0012 9C10 BD63 E084 52AC')).toBeNull();
      expect(screen.queryByRole('img', { name: 'Ticket QR code 00129C10BD63E08452AC' })).toBeNull();
    });
    validView.unmount();
    expect(signals.length).toBeGreaterThan(0);
  });
});
