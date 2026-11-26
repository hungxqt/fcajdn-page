import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminCheckInView } from './AdminCheckInView';
import { useAdminCheckIn } from './useAdminCheckIn';
import { ApiError } from '../../../lib/api';

const mocks = vi.hoisted(() => ({
  apiFetch: vi.fn(),
  listEvents: vi.fn(),
  loadPack: vi.fn(),
  loadOutbox: vi.fn(),
  verify: vi.fn(),
  sync: vi.fn(),
  scannerStart: vi.fn(),
  scannerStop: vi.fn(),
  toggleFlash: vi.fn(),
  decode: vi.fn<(payload: string) => void>(),
}));

vi.mock('../../../lib/api', async (importOriginal) => ({
  ...await importOriginal<typeof import('../../../lib/api')>(),
  apiFetch: mocks.apiFetch,
  syncEventCheckIns: mocks.sync,
}));
vi.mock('../../../lib/offlineCheckInStore', () => ({
  loadOfflinePack: mocks.loadPack,
  loadOfflineOutbox: mocks.loadOutbox,
  verifyOfflineCredential: mocks.verify,
  applyOfflineSyncOutcome: vi.fn(),
}));
vi.mock('qr-scanner', () => ({
  default: class {
    constructor(_video: HTMLVideoElement, decode: (value: { data: string }) => void) {
      mocks.decode.mockImplementation((payload) => decode({ data: payload }));
    }
    start = mocks.scannerStart;
    stop = mocks.scannerStop;
    destroy() {}
    async hasFlash() { return true; }
    toggleFlash = mocks.toggleFlash;
    isFlashOn() { return mocks.toggleFlash.mock.calls.length % 2 === 1; }
  },
}));

const payload = 'EH1:7A2F9C10BD63E08452AC';
const nextPayload = 'EH1:00112233445566778899';
const event = {
  id: 'event-1', title: 'Gate event', status: 'published',
  starts_at: new Date(Date.now() - 600_000).toISOString(),
  ends_at: new Date(Date.now() + 3_600_000).toISOString(),
};
const response = {
  result: 'checked_in', ticket_id: payload.slice(4),
  participant: { name: 'Gate guest', type: 'attendee' },
  check_in: { id: 'check-in-1', checked_in_at: event.starts_at, method: 'qr', checked_in_by: { name: 'Staff' } },
};
const post = vi.fn();
const stopTrack = vi.fn();
const getUserMedia = vi.fn();
const vibrate = vi.fn();
const audioContext = vi.fn();
const setFrequency = vi.fn();
let events: typeof event[];

function eventPage(data: typeof event[], page = 1, totalPages = 1, totalItems = data.length) {
  return { data, meta: { page, page_size: 20, total_pages: totalPages, total_items: totalItems } };
}

function pastEvents(count: number) {
  return Array.from({ length: count }, (_, index) => ({
    ...event,
    id: `old-${index}`,
    title: `Past event ${index}`,
    status: 'completed',
    starts_at: new Date(Date.parse(event.starts_at) - (index + 2) * 86_400_000).toISOString(),
    ends_at: new Date(Date.parse(event.ends_at) - (index + 2) * 86_400_000).toISOString(),
  }));
}

function Page() {
  return <AdminCheckInView model={useAdminCheckIn()} />;
}

function openPage(query = '?event_id=event-1') {
  return render(<MemoryRouter initialEntries={['/admin/check-in' + query]}><Page /></MemoryRouter>);
}

async function openExpress() {
  openPage();
  fireEvent.click(await screen.findByRole('button', { name: 'Express' }));
  fireEvent.click(screen.getByRole('button', { name: /Scan QR with camera/i }));
  await screen.findByText('Scanning for QR code...');
}

function decode(value = payload) {
  act(() => mocks.decode(value));
}

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  vi.stubGlobal('innerWidth', 1024);
  events = [event];
  mocks.loadPack.mockResolvedValue(null);
  mocks.loadOutbox.mockResolvedValue([]);
  post.mockResolvedValue(response);
  mocks.listEvents.mockImplementation(() => Promise.resolve(eventPage(events)));
  mocks.apiFetch.mockImplementation((url, options) => {
    if (options?.method === 'POST') return post(options.body);
    if (url === '/api/v1/admin/events') {
      return mocks.listEvents(options?.query?.page);
    }
    if (url === '/api/v1/events/event-1') return Promise.resolve(event);
    return Promise.resolve({ data: [], summary: {}, meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } });
  });
  getUserMedia.mockResolvedValue({ getTracks: () => [{ stop: stopTrack }] });
  vi.stubGlobal('isSecureContext', true);
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
  Object.defineProperty(navigator, 'vibrate', { configurable: true, value: vibrate });
  vi.stubGlobal('AudioContext', class {
    constructor() { audioContext(); }
    state = 'running';
    currentTime = 0;
    destination = {};
    close = vi.fn().mockResolvedValue(undefined);
    createOscillator = () => ({
      disconnect: vi.fn(), frequency: { setValueAtTime: setFrequency }, connect: vi.fn(), start: vi.fn(), stop: vi.fn(), addEventListener: vi.fn(),
    });
    createGain = () => ({ gain: { setValueAtTime: vi.fn() }, connect: vi.fn(), disconnect: vi.fn() });
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'mediaDevices');
  Reflect.deleteProperty(navigator, 'vibrate');
});

describe('check-in at the gate', () => {
  it('resumes decoding after retry succeeds without reacquiring the camera', async () => {
    post.mockRejectedValueOnce(new ApiError({ status: 504, code: 'http_504', description: 'Timeout' }));
    await openExpress();
    decode();
    const retry = await screen.findByRole('button', { name: /Retry with the same ticket code/i });
    decode(nextPayload);
    expect(post).toHaveBeenCalledTimes(1);
    fireEvent.click(retry);
    await waitFor(() => expect(retry).not.toBeInTheDocument());
    decode();
    expect(post).toHaveBeenCalledTimes(2);
    decode(nextPayload);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(3));
    expect(mocks.scannerStart).toHaveBeenCalledTimes(1);
    expect(getUserMedia).toHaveBeenCalledTimes(1);
    expect(stopTrack).not.toHaveBeenCalled();
  });

  it.each([nextPayload, payload])('keeps Express scanning after a manual POST overlaps a decode, then accepts %s', async (nextCode) => {
    let resolveManual!: (value: typeof response) => void;
    post.mockReturnValueOnce(new Promise<typeof response>((resolve) => { resolveManual = resolve; }));
    await openExpress();
    fireEvent.change(screen.getByRole('textbox', { name: 'Ticket code' }), { target: { value: payload.slice(4) } });
    fireEvent.click(screen.getByRole('button', { name: 'Check-in' }));
    expect(post).toHaveBeenCalledExactlyOnceWith({ method: 'manual', ticket_id: payload.slice(4) });

    await act(async () => mocks.decode(payload));
    expect(post).toHaveBeenCalledTimes(1);
    const keptScanning = screen.queryByText('Scanning for QR code...') !== null;

    await act(async () => resolveManual({ ...response, check_in: { ...response.check_in, method: 'manual' } }));
    await screen.findByRole('heading', { name: 'Check-in successful' });
    await act(async () => mocks.decode(nextCode));

    expect(post).toHaveBeenNthCalledWith(2, { method: 'qr', qr_payload: nextCode });
    expect(keptScanning).toBe(true);
    expect(getUserMedia).toHaveBeenCalledTimes(1);
    expect(stopTrack).not.toHaveBeenCalled();
  });

  it('tries the API again without an online event and exits fallback after manual sync', async () => {
    mocks.loadPack.mockResolvedValue({ summary: { eventId: event.id, totalEntries: 1 } });
    mocks.verify.mockResolvedValue({ kind: 'verified', response });
    post.mockRejectedValueOnce(new ApiError({ status: 502, code: 'http_502', description: 'Gateway' }));
    await openExpress();
    decode();
    await screen.findByText('Offline mode');
    await waitFor(() => expect(mocks.verify).toHaveBeenCalledTimes(1));
    decode(nextPayload);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByText('Offline mode')).not.toBeInTheDocument());
    post.mockRejectedValueOnce(new ApiError({ status: 504, code: 'http_504', description: 'Timeout' }));
    mocks.loadOutbox.mockResolvedValue([{ ticket_id: payload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
    decode('EH1:FFFFFFFFFFFFFFFFFFFF');
    mocks.sync.mockResolvedValue({ checked_in_count: 1, already_checked_in_count: 0, conflict_count: 0, results: [] });
    fireEvent.click(await screen.findByRole('button', { name: 'Sync 1 offline check-ins' }));
    await waitFor(() => expect(mocks.sync).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByText('Offline mode')).not.toBeInTheDocument());
  });

  it('selects the sole open event and restores the chosen scan mode on remount', async () => {
    const first = openPage('');
    expect(await screen.findByRole('button', { name: 'Change event' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Select Gate event' })).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Express' }));
    first.unmount();
    openPage();
    expect(await screen.findByRole('button', { name: 'Express' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('keeps the chooser open when two events are in the check-in window', async () => {
    events = [event, { ...event, id: 'event-2', title: 'Other event' }];
    openPage('');
    await screen.findByRole('button', { name: 'Select Other event' });
    expect(screen.queryByRole('button', { name: 'Express' })).not.toBeInTheDocument();
  });

  it('leaves the first page selectable when proving uniqueness would require multiple additional pages', async () => {
    const history = pastEvents(40);
    mocks.listEvents.mockResolvedValueOnce(eventPage([event, ...history.slice(0, 19)], 1, 3, 41))
      .mockResolvedValueOnce(eventPage(history.slice(19, 39), 2, 3, 41))
      .mockResolvedValueOnce(eventPage(history.slice(39), 3, 3, 41));
    openPage('');

    const option = await screen.findByRole('button', { name: 'Select Gate event' });
    expect(mocks.listEvents.mock.calls).toEqual([[1]]);
    expect(screen.queryByRole('button', { name: 'Express' })).not.toBeInTheDocument();
    fireEvent.click(option);
    expect(await screen.findByRole('button', { name: 'Change event' })).toBeInTheDocument();
  });

  it('keeps the chooser usable when the optional second page fails', async () => {
    mocks.listEvents.mockResolvedValueOnce(eventPage([event, ...pastEvents(19)], 1, 2, 21))
      .mockRejectedValueOnce(new ApiError({ status: 504, code: 'http_504', description: 'Timeout' }));
    openPage('');

    const option = await screen.findByRole('button', { name: 'Select Gate event' });
    expect(mocks.listEvents.mock.calls).toEqual([[1], [2]]);
    expect(mocks.apiFetch).toHaveBeenCalledWith('/api/v1/admin/events', expect.objectContaining({
      maxAttempts: 1, query: expect.objectContaining({ page: 2 }),
    }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    fireEvent.click(option);
    expect(await screen.findByRole('button', { name: 'Change event' })).toBeInTheDocument();
  });

  it.each([true, false])('uses the second and final page to check uniqueness (another open event: %s)', async (anotherOpenEvent) => {
    const history = pastEvents(20);
    const finalEvent = anotherOpenEvent
      ? { ...history[19], id: 'event-2', status: 'published', ends_at: event.ends_at }
      : history[19];
    mocks.listEvents.mockResolvedValueOnce(eventPage([event, ...history.slice(0, 19)], 1, 2, 21))
      .mockResolvedValueOnce(eventPage([finalEvent], 2, 2, 21));
    openPage('');

    if (anotherOpenEvent) {
      expect(await screen.findByRole('button', { name: 'Select Gate event' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Change event' })).not.toBeInTheDocument();
    } else {
      expect(await screen.findByRole('button', { name: 'Change event' })).toBeInTheDocument();
    }
    expect(mocks.listEvents.mock.calls).toEqual([[1], [2]]);
  });

  it('uses distinct feedback and one audio context, respecting the feedback toggle', async () => {
    post.mockResolvedValueOnce(response).mockResolvedValueOnce({ ...response, result: 'already_checked_in' });
    await openExpress();
    decode();
    await waitFor(() => expect(vibrate).toHaveBeenCalledTimes(1));
    expect(screen.getByText(/Gate guest checked in at/, { selector: 'aside strong' }).closest('aside')).toHaveClass('bg-status-success-surface');
    decode(nextPayload);
    await waitFor(() => expect(vibrate).toHaveBeenCalledTimes(2));
    expect(screen.getByText(/Gate guest was already checked in at/, { selector: 'aside strong' }).closest('aside')).toHaveClass('bg-status-warning-surface');
    decode('bad QR');
    expect(await screen.findByText('Invalid QR code')).toBeInTheDocument();
    expect(vibrate).toHaveBeenCalledTimes(3);
    expect(new Set(vibrate.mock.calls.map(([pattern]) => JSON.stringify(pattern))).size).toBe(3);
    expect(new Set(setFrequency.mock.calls.map(([frequency]) => frequency)).size).toBe(3);
    expect(audioContext).toHaveBeenCalledTimes(1);
    vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: true })));
    decode('reduced-motion bad QR');
    expect(setFrequency).toHaveBeenCalledTimes(4);
    expect(vibrate).toHaveBeenCalledTimes(3);
    fireEvent.click(screen.getByRole('checkbox', { name: /Sound\/Vibration/ }));
    decode('another bad QR');
    expect(setFrequency).toHaveBeenCalledTimes(4);
    expect(vibrate).toHaveBeenCalledTimes(3);
  });

  it('offers the flash control and requires an explicit resume at the scanner after hiding', async () => {
    await openExpress();
    const flash = await screen.findByRole('button', { name: /Flash/i });
    fireEvent.click(flash);
    await waitFor(() => expect(flash).toHaveAttribute('aria-pressed', 'true'));
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    fireEvent(document, new Event('visibilitychange'));
    visibility.mockReturnValue('visible');
    fireEvent(document, new Event('visibilitychange'));
    const resume = screen.getByRole('button', { name: /Resume scanning/i });
    expect(mocks.scannerStart).toHaveBeenCalledTimes(1);
    fireEvent.click(resume);
    await waitFor(() => expect(mocks.scannerStart).toHaveBeenCalledTimes(2));
  });

  it('formats partially typed and pasted codes, counts digits, and clears the field', async () => {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { readText: vi.fn().mockResolvedValue('7a2f-9c10 bd63-e084-52ac') } });
    openPage();
    const input = await screen.findByRole('textbox', { name: 'Ticket code' });
    fireEvent.change(input, { target: { value: '00é 1-x2a' } });
    expect(input).toHaveValue('0012-A');
    expect(screen.getByText('5/20')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Paste' }));
    await waitFor(() => expect(input).toHaveValue('7A2F-9C10-BD63-E084-52AC'));
    expect(screen.getByText('20/20')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear' }));
    expect(input).toHaveValue('');
    expect(screen.getByText('0/20')).toBeInTheDocument();
    Reflect.deleteProperty(navigator, 'clipboard');
  });
});
