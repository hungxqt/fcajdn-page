import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';

type DecodeCallback = (result: { data: string; cornerPoints: { x: number; y: number }[] }) => void;

interface MockScannerInstance {
  video: HTMLVideoElement;
  onDecode: DecodeCallback;
  options: Record<string, unknown>;
  start: ReturnType<typeof vi.fn>;
  stop: ReturnType<typeof vi.fn>;
  destroy: ReturnType<typeof vi.fn>;
}

const scannerMocks = vi.hoisted(() => {
  const instances: MockScannerInstance[] = [];
  let nextStartImpl: ((instance: MockScannerInstance) => Promise<void>) | null = null;

  class MockQrScanner {
    video: HTMLVideoElement;
    onDecode: DecodeCallback;
    options: Record<string, unknown>;
    start: ReturnType<typeof vi.fn>;
    stop: ReturnType<typeof vi.fn>;
    destroy: ReturnType<typeof vi.fn>;

    constructor(
      video: HTMLVideoElement,
      onDecode: DecodeCallback,
      options: Record<string, unknown>,
    ) {
      this.video = video;
      this.onDecode = onDecode;
      this.options = options;
      this.stop = vi.fn();
      this.destroy = vi.fn();
      this.start = vi.fn(async () => {
        if (nextStartImpl) {
          return nextStartImpl(this);
        }
      });
      instances.push(this);
    }
  }

  return {
    instances,
    MockQrScanner,
    setNextStartImpl: (fn: ((instance: MockScannerInstance) => Promise<void>) | null) => {
      nextStartImpl = fn;
    },
    reset: () => {
      instances.length = 0;
      nextStartImpl = null;
    },
  };
});

vi.mock('qr-scanner', () => ({
  default: scannerMocks.MockQrScanner,
}));

import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { QrScannerPanel } from '../check-in/QrScannerPanel';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

function installMediaDevicesStub() {
  const trackStop = vi.fn();
  const fakeStream = {
    getTracks: () => [{ stop: trackStop }],
    getVideoTracks: () => [{ stop: trackStop, label: 'Back Camera' }],
  };
  const getUserMedia = vi.fn().mockResolvedValue(fakeStream);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: {
      getUserMedia,
      enumerateDevices: vi.fn().mockResolvedValue([{ kind: 'videoinput', deviceId: 'cam-1' }]),
    },
  });
  Object.defineProperty(window, 'isSecureContext', {
    configurable: true,
    value: true,
  });
  return { trackStop, fakeStream, getUserMedia };
}

describe('Phone Camera QR Scanner (Task 6)', () => {
  beforeEach(() => {
    scannerMocks.reset();
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'visible',
    });
    delete (window as unknown as Record<string, unknown>).BarcodeDetector;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('does not request camera until clicking Scan QR, explains local QR decoding, configures playsInline + muted + environment camera, and handles permission denial with recoverable restart', async () => {
    const media = installMediaDevicesStub();
    const onDecoded = vi.fn();

    // The app probes getUserMedia itself so qr-scanner cannot swallow a real denial.
    media.getUserMedia.mockRejectedValueOnce(new DOMException('Permission denied', 'NotAllowedError'));

    const { container } = render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);

    // Idle before click: zero scanner instances created
    expect(scannerMocks.instances).toHaveLength(0);
    expect(screen.getByText(/decoded for QR codes on your device/i)).toBeInTheDocument();

    const video = container.querySelector('video') as HTMLVideoElement;
    expect(video).not.toBeNull();
    expect(video.playsInline).toBe(true);
    expect(video.muted).toBe(true);

    // Click Scan QR -> permission denied -> concise explanation, no repeated auto-prompts
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText('Camera permission is needed to scan QR codes. You can enter the ticket code manually.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: /Scan QR/i })).toHaveFocus());
    expect(scannerMocks.instances).toHaveLength(0);
    expect(media.getUserMedia).toHaveBeenCalledTimes(1);

    // Recoverable restart: next click succeeds
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Stop camera' })).toHaveFocus());
    expect(scannerMocks.instances).toHaveLength(1);
    expect(scannerMocks.instances[0].start).toHaveBeenCalledTimes(1);
    expect(scannerMocks.instances[0].options).toMatchObject({
      preferredCamera: 'environment',
      returnDetailedScanResult: true,
      maxScansPerSecond: 5,
    });
  });

  it('handles unsupported camera and insecure context gracefully without breaking manual flow', async () => {
    const onDecoded = vi.fn();

    // 1. Missing mediaDevices
    Object.defineProperty(navigator, 'mediaDevices', {
      configurable: true,
      value: undefined,
    });
    const { unmount } = render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/does not support the camera/i)).toBeInTheDocument();
    expect(scannerMocks.instances).toHaveLength(0);
    unmount();

    // 2. Camera not found thrown by qr-scanner
    installMediaDevicesStub();
    scannerMocks.setNextStartImpl(async () => {
      throw 'Camera not found.';
    });
    render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/No camera is available/i)).toBeInTheDocument();
    expect(scannerMocks.instances).toHaveLength(1);
    expect(scannerMocks.instances[0].destroy).toHaveBeenCalledTimes(1);
  });

  it('rejects non-EH1 QR codes with "Invalid QR code" without fetch, enforces synchronous single-scan guard, and resumes only after clicking "Scan next ticket"', async () => {
    installMediaDevicesStub();
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    const onDecoded = vi.fn();

    render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();

    const activeScanner = scannerMocks.instances[0];

    // Unrelated URL & unknown version -> shows "Invalid QR code", zero fetch, zero onDecoded
    act(() => {
      activeScanner.onDecode({ data: 'https://evil.example/steal', cornerPoints: [] });
    });
    expect(screen.getByText('Invalid QR code')).toBeInTheDocument();
    expect(onDecoded).not.toHaveBeenCalled();
    expect(fetchSpy).not.toHaveBeenCalled();

    act(() => {
      activeScanner.onDecode({ data: 'EH2:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });
    expect(onDecoded).not.toHaveBeenCalled();

    // Two synchronous valid frames in the same tick -> ONLY ONE accepted!
    act(() => {
      activeScanner.onDecode({ data: 'EH1:00129C10BD63E08452AC', cornerPoints: [] });
      activeScanner.onDecode({ data: 'EH1:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });

    expect(onDecoded).toHaveBeenCalledTimes(1);
    expect(onDecoded).toHaveBeenCalledWith('EH1:00129C10BD63E08452AC');
    expect(activeScanner.stop).toHaveBeenCalledTimes(1);

    // Further frames while paused are ignored until "Scan next ticket"
    act(() => {
      activeScanner.onDecode({ data: 'EH1:BBBBBBBBBBBBBBBBBBBB', cornerPoints: [] });
    });
    expect(onDecoded).toHaveBeenCalledTimes(1);

    // Resume explicitly via "Scan next ticket"
    fireEvent.click(screen.getByRole('button', { name: /Scan next ticket/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();

    const resumedScanner = scannerMocks.instances[scannerMocks.instances.length - 1];
    act(() => {
      resumedScanner.onDecode({ data: 'EH1:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });
    expect(onDecoded).toHaveBeenCalledTimes(2);
    expect(onDecoded).toHaveBeenLastCalledWith('EH1:7A2F9C10BD63E08452AC');
  });

  it('restarts an accepted scanner when switching either scan mode', async () => {
    installMediaDevicesStub();
    const onDecoded = vi.fn();
    const { rerender } = render(
      <QrScannerPanel enabled continuous={false} restartToken={0} onDecoded={onDecoded} />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    act(() => {
      scannerMocks.instances[0].onDecode({ data: 'EH1:00129C10BD63E08452AC', cornerPoints: [] });
    });
    expect(screen.getByText(/QR code read/i)).toBeInTheDocument();

    rerender(<QrScannerPanel enabled continuous restartToken={0} onDecoded={onDecoded} />);
    await waitFor(() => expect(scannerMocks.instances).toHaveLength(2));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();

    act(() => {
      scannerMocks.instances[1].onDecode({ data: 'EH1:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });
    expect(screen.getByText(/QR code read/i)).toBeInTheDocument();

    rerender(<QrScannerPanel enabled continuous={false} restartToken={0} onDecoded={onDecoded} />);
    await waitFor(() => expect(scannerMocks.instances).toHaveLength(3));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Stop camera' })).toHaveFocus());
  });

  it('destroys scanner and stops tracks on hidden visibility (without auto-resuming), enabled=false, and unmount during unresolved start', async () => {
    const { trackStop, fakeStream } = installMediaDevicesStub();
    const onDecoded = vi.fn();

    scannerMocks.setNextStartImpl(async (inst) => {
      Object.defineProperty(inst.video, 'srcObject', {
        configurable: true,
        writable: true,
        value: fakeStream,
      });
    });

    const { rerender, unmount } = render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();

    const firstInstance = scannerMocks.instances[0];

    // 1. Document becomes hidden -> destroys scanner & stops tracks; returning to visible requires explicit resume
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'hidden',
    });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    expect(firstInstance.destroy).toHaveBeenCalledTimes(1);
    expect(trackStop).toHaveBeenCalled();

    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'visible',
    });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    // Must NOT auto-start a second scanner without user click
    expect(scannerMocks.instances).toHaveLength(1);
    expect(screen.getByRole('button', { name: /Scan QR/i })).toBeInTheDocument();

    // 2. Restart and then set enabled={false} (manual mode / closed event) -> destroys immediately
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    const secondInstance = scannerMocks.instances[1];

    rerender(<QrScannerPanel enabled={false} onDecoded={onDecoded} />);
    expect(secondInstance.destroy).toHaveBeenCalledTimes(1);
    unmount();

    // 3. Unmount during an unresolved scanner.start() -> destroys late instance and suppresses callbacks
    let resolvePendingStart: (() => void) | null = null;
    scannerMocks.setNextStartImpl(
      () =>
        new Promise<void>((resolve) => {
          resolvePendingStart = resolve;
        }),
    );

    const pendingRender = render(<QrScannerPanel enabled={true} onDecoded={onDecoded} />);
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    await waitFor(() => {
      expect(scannerMocks.instances).toHaveLength(3);
    });
    const thirdInstance = scannerMocks.instances[2];

    pendingRender.unmount();

    await act(async () => {
      resolvePendingStart?.();
    });

    expect(thirdInstance.destroy).toHaveBeenCalledTimes(1);
    act(() => {
      thirdInstance.onDecode({ data: 'EH1:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });
    expect(onDecoded).not.toHaveBeenCalled();
  });

  it('integrates with AdminCheckInPage: submits scanned QR with BarcodeDetector absent, and disposes scanner on event switch, manual mode, and logout', async () => {
    installMediaDevicesStub();
    scannerMocks.setNextStartImpl(null);
    setCsrfToken('csrf-admin');

    const now = Date.now();
    const ev1 = {
      id: 'ev-1',
      title: 'Event One',
      status: 'published',
      starts_at: new Date(now + 3600 * 1000).toISOString(),
      ends_at: new Date(now + 4 * 3600 * 1000).toISOString(),
      timezone: 'Asia/Ho_Chi_Minh',
      location: { type: 'in_person', venue_name: 'Room 1', venue_address: null, online_url: null },
      capacity: 50,
      registered_count: 10,
      seats_remaining: 40,
      registration_closes_at: null,
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      speaker_materials_closes_at: null,
      max_speakers: null,
      approved_speaker_count: 0,
      published_at: '2026-11-01T00:00:00Z',
      cancelled_at: null,
      cancellation_reason: null,
      created_at: '2026-11-01T00:00:00Z',
      updated_at: '2026-11-01T00:00:00Z',
    };
    const ev2 = { ...ev1, id: 'ev-2', title: 'Event Two' };

    const qrPosts: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
            email: 'admin@example.com',
            name: 'Admin',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [ev1, ev2],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify({ ...ev1, description: '', viewer: null }), {
          status: 200,
        });
      }
      if (url === '/api/v1/events/ev-2') {
        return new Response(JSON.stringify({ ...ev2, description: '', viewer: null }), {
          status: 200,
        });
      }
      if (url === '/api/v1/admin/events/ev-1/check-ins' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        qrPosts.push(body);
        return new Response(
          JSON.stringify({
            result: 'checked_in',
            ticket_id: '7A2F9C10BD63E08452AC',
            participant: { name: 'Hoàng Minh', type: 'attendee' },
            check_in: {
              id: 'ci-qr-1',
              checked_in_at: '2026-12-20T01:30:00Z',
              method: 'qr',
              checked_in_by: { id: 'u-admin', name: 'Admin' },
            },
          }),
          { status: 201 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
            summary: { checked_in_total: 0, checked_in_attendees: 0, checked_in_speakers: 0 },
          }),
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

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Event One' })).toBeInTheDocument();
    expect('BarcodeDetector' in window).toBe(false);

    // Start scanner & scan valid QR -> calls shared submitCredential with method: 'qr'
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    const inst1 = scannerMocks.instances[0];

    await act(async () => {
      inst1.onDecode({ data: 'EH1:7A2F9C10BD63E08452AC', cornerPoints: [] });
    });

    await waitFor(() => {
      expect(qrPosts).toEqual([{ method: 'qr', qr_payload: 'EH1:7A2F9C10BD63E08452AC' }]);
    });
    expect(await screen.findByText('Check-in successful')).toBeInTheDocument();
    expect(screen.getByText('Hoàng Minh')).toBeInTheDocument();

    // Resume scanner, then switch to manual mode -> destroys active scanner
    fireEvent.click(screen.getByRole('button', { name: /Scan next code/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    const inst2 = scannerMocks.instances[1];

    fireEvent.click(screen.getByRole('button', { name: /Switch to manual entry/i }));
    expect(inst2.destroy).toHaveBeenCalledTimes(1);

    // Start scanner again, then switch event -> destroys scanner
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    const inst3 = scannerMocks.instances[2];

    fireEvent.click(screen.getByRole('button', { name: /Change event/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Select Event Two/i }));
    expect(await screen.findByRole('heading', { name: 'Event Two' })).toBeInTheDocument();
    // Wait for the disposal as the sign-out step below does: under full-suite load it failed
    // as an immediate assertion while passing alone.
    await waitFor(() => {
      expect(inst3.destroy).toHaveBeenCalledTimes(1);
    });

    // Start scanner on Event Two, then logout -> destroys scanner immediately
    fireEvent.click(screen.getByRole('button', { name: /Scan QR/i }));
    expect(await screen.findByText(/Scanning for QR code/i)).toBeInTheDocument();
    const inst4 = scannerMocks.instances[3];

    const accountMenu = screen.getByRole('button', { name: 'Open account menu' });
    fireEvent.pointerDown(accountMenu, { button: 0, ctrlKey: false });
    fireEvent.click(await screen.findByRole('menuitem', { name: /Sign out/i }));
    await waitFor(() => {
      expect(inst4.destroy).toHaveBeenCalledTimes(1);
    });
  }, 15_000);
});
