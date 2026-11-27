import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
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
    if (url.endsWith('/check-ins/progress')) {
      return Promise.resolve({ checked_in_attendees: 0, confirmed_attendees: 0, checked_in_speakers: 0, approved_speakers: 0 });
    }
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
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'mediaDevices');
  Reflect.deleteProperty(navigator, 'vibrate');
});

describe('check-in at the gate', () => {
  it('refreshes progress above the scanner and history after manual entry, QR, and offline sync', async () => {
    const historyUrl = '/api/v1/admin/events/event-1/check-ins';
    const progressUrl = historyUrl + '/progress';
    const historyRequests = () => mocks.apiFetch.mock.calls
      .filter(([path, options]) => path === historyUrl && options?.method !== 'POST').length;
    const otherFetch = mocks.apiFetch.getMockImplementation()!;
    const progress = vi.fn()
      .mockResolvedValueOnce({ checked_in_attendees: 39, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 })
      .mockResolvedValueOnce({ checked_in_attendees: 40, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 })
      .mockResolvedValueOnce({ checked_in_attendees: 41, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 })
      .mockResolvedValueOnce({ checked_in_attendees: 42, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 });
    mocks.apiFetch.mockImplementation((url, options) => url === progressUrl ? progress() : otherFetch(url, options));
    mocks.loadOutbox.mockResolvedValue([{ ticket_id: nextPayload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
    mocks.sync.mockResolvedValue({ checked_in_count: 1, already_checked_in_count: 0, conflict_count: 0, results: [] });
    openPage();

    const meter = await screen.findByRole('progressbar', { name: 'Total check-in progress' });
    const camera = screen.getByRole('button', { name: /Scan QR with camera/i });
    expect(meter.compareDocumentPosition(camera) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText('Checked in: 39/120 guests · 3/5 speakers')).toBeInTheDocument();
    expect(historyRequests()).toBe(1);

    fireEvent.change(screen.getByRole('textbox', { name: 'Ticket code' }), { target: { value: payload.slice(4) } });
    fireEvent.click(screen.getByRole('button', { name: 'Check-in' }));
    await screen.findByText('Checked in: 40/120 guests · 3/5 speakers');
    expect(historyRequests()).toBe(2);

    fireEvent.click(screen.getByRole('button', { name: 'Express' }));
    fireEvent.click(camera);
    await screen.findByText('Scanning for QR code...');
    decode();
    await screen.findByText('Checked in: 41/120 guests · 3/5 speakers');
    expect(historyRequests()).toBe(3);

    fireEvent.click(screen.getByRole('button', { name: 'Sync 1 offline check-ins' }));
    await screen.findByText('Checked in: 42/120 guests · 3/5 speakers');
    expect(historyRequests()).toBe(4);
    expect(progress).toHaveBeenCalledTimes(4);
  });

  it('clears the progress Offline hint after a successful poll without another scan or sync', async () => {
    vi.useFakeTimers();
    const progressUrl = '/api/v1/admin/events/event-1/check-ins/progress';
    const otherFetch = mocks.apiFetch.getMockImplementation()!;
    const snapshot = { checked_in_attendees: 39, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 };
    const progress = vi.fn()
      .mockResolvedValueOnce(snapshot)
      .mockRejectedValueOnce(new ApiError({ status: 0, code: 'network_error', description: 'Network interrupted' }))
      .mockResolvedValueOnce({ ...snapshot, checked_in_attendees: 40 });
    mocks.apiFetch.mockImplementation((url, options) => url === progressUrl ? progress() : otherFetch(url, options));
    mocks.loadPack.mockResolvedValue({ summary: { eventId: event.id, totalEntries: 1 } });
    mocks.verify.mockResolvedValue({ kind: 'verified', response });
    post.mockRejectedValueOnce(new ApiError({ status: 502, code: 'http_502', description: 'Gateway' }));

    await act(async () => { openPage(); });
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Express' })); });
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: /Scan QR with camera/i })); });
    await act(async () => mocks.decode(payload));
    expect(screen.getByText('Offline mode')).toBeInTheDocument();
    expect(mocks.verify).toHaveBeenCalledTimes(1);
    expect(navigator.onLine).toBe(true);

    const progressPanel = within(screen.getByRole('progressbar').parentElement!);
    await act(async () => { await vi.advanceTimersByTimeAsync(18_000); });
    expect(progressPanel.getByRole('status')).toHaveTextContent('Offline');
    expect(progressPanel.getByText(/Checked in: 39\/120 guests/)).toBeInTheDocument();
    await act(async () => { await vi.advanceTimersByTimeAsync(36_000); });
    expect(progressPanel.getByText(/Checked in: 40\/120 guests/)).toBeInTheDocument();
    expect(progressPanel.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.getByText('Offline mode')).toBeInTheDocument();
    expect(post).toHaveBeenCalledTimes(1);
    expect(mocks.sync).not.toHaveBeenCalled();
  });

  it('refreshes the selected event history and progress as soon as a guest receipt is confirmed', async () => {
    vi.useFakeTimers();
    const historyUrl = '/api/v1/admin/events/event-1/check-ins';
    const progressUrl = historyUrl + '/progress';
    const getCount = (url: string) => mocks.apiFetch.mock.calls.filter(([path, options]) => path === url && options?.method !== 'POST').length;
    let confirmReceipt!: (receipt: typeof response) => void;
    const guestReceipt = new Promise<typeof response>((resolve) => { confirmReceipt = resolve; });

    function GuestReceiptPage() {
      const model = useAdminCheckIn();
      const eventId = model.selectedEventId;
      return (
        <>
          <button onClick={() => { void guestReceipt.then(() => model.refreshAfterOnlineReceipt(eventId)); }}>
            Check in guest
          </button>
          <AdminCheckInView model={model} />
        </>
      );
    }

    await act(async () => {
      render(<MemoryRouter initialEntries={['/admin/check-in?event_id=event-1']}><GuestReceiptPage /></MemoryRouter>);
    });
    const historyBefore = getCount(historyUrl);
    const checkedAt = Date.now();
    expect(historyBefore).toBeGreaterThan(0);
    expect(getCount(progressUrl)).toBe(1);

    fireEvent.click(screen.getByRole('button', { name: 'Check in guest' }));
    expect(getCount(historyUrl)).toBe(historyBefore);
    expect(getCount(progressUrl)).toBe(1);
    await act(async () => confirmReceipt(response));

    expect(getCount(historyUrl)).toBe(historyBefore + 1);
    expect(getCount(progressUrl)).toBe(2);
    expect(Date.now()).toBe(checkedAt);
  });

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

describe('guest search at the check-in desk', () => {
  const searchPath = '/api/v1/admin/events/event-1/check-in/guests';
  const admitPath = '/api/v1/admin/events/event-1/check-in/participations/guest-1';
  const historyPath = '/api/v1/admin/events/event-1/check-ins';
  const guest = { id: 'guest-1', name: 'Đặng Guest', email: 'guest@example.test', type: 'attendee', status: 'registered', checked_in_at: null, eligible: true };
  const pending = { ...guest, id: 'guest-2', name: 'Pending Guest', email: 'pending@example.test', type: 'speaker', status: 'pending', eligible: false };
  const checked = { ...guest, id: 'guest-3', name: 'Checked Guest', email: 'checked@example.test', checked_in_at: event.starts_at, eligible: false };

  function setupSearch() {
    const defaultFetch = mocks.apiFetch.getMockImplementation()!;
    const search = vi.fn().mockResolvedValue({ data: [guest, pending, checked] });
    const admit = vi.fn().mockResolvedValue({
      ...response,
      participant: { name: guest.name, type: guest.type },
      check_in: { ...response.check_in, method: 'manual_search' },
    });
    const history = vi.fn(defaultFetch);
    mocks.apiFetch.mockImplementation((url, options) => {
      if (url === searchPath) return search(options.query.q);
      if (url === admitPath) return admit(options);
      if (url === historyPath) return history(url, options);
      return defaultFetch(url, options);
    });
    return { search, admit, history };
  }

  it('debounces trimmed name or email and shows check-in only for eligible guests', async () => {
    const { search, admit, history } = setupSearch();
    openPage();
    fireEvent.click(await screen.findByRole('button', { name: 'Express' }));
    const input = screen.getByRole('searchbox', { name: 'Name or email' });
    fireEvent.change(input, { target: { value: 'd' } });
    expect(screen.getByText('Enter at least 2 characters.')).toBeVisible();
    expect(search).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: 'da' } });
    fireEvent.change(input, { target: { value: '  dang  ' } });
    expect(search).not.toHaveBeenCalled();
    await screen.findByText(guest.email);
    expect(search).toHaveBeenCalledExactlyOnceWith('dang');
    const matches = within(screen.getByRole('list', { name: 'Matching guests' }));
    expect(matches.getByText('Speaker')).toBeVisible();
    expect(matches.getByText('Proposal pending review')).toBeVisible();
    expect(matches.getByText(/Checked in at/)).toBeVisible();
    const historyBeforeAdmission = history.mock.calls.length;
    history.mockResolvedValue({
      data: [{
        ...response.check_in,
        method: 'manual_search',
        ticket_id: response.ticket_id,
        participant: { name: guest.name, type: guest.type },
      }],
      meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
      summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Check in Đặng Guest' }));
    expect(admit).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ method: 'POST', retryOnTransient: false }));
    expect(await screen.findByText(/Đặng Guest checked in at/)).toBeVisible();
    expect(screen.queryByRole('button', { name: /^Check in / })).not.toBeInTheDocument();
    expect(vibrate).toHaveBeenCalledWith(60);
    expect(history.mock.calls.length).toBeGreaterThan(historyBeforeAdmission);
    const historyRegion = within(screen.getByRole('region', { name: 'Check-in history' }));
    expect(await historyRegion.findByText('Guest search · Staff')).toBeVisible();
  });

  it('disables an ineligible guest immediately and refreshes the results', async () => {
    const { admit, search } = setupSearch();
    admit.mockRejectedValueOnce(new ApiError({ status: 409, code: 'participation_ineligible', description: 'Ineligible' }));
    search.mockResolvedValueOnce({ data: [guest, pending] })
      .mockResolvedValueOnce({ data: [{ ...guest, eligible: false, status: 'revoked' }] });
    openPage();
    fireEvent.click(await screen.findByRole('button', { name: 'Express' }));
    fireEvent.change(screen.getByRole('searchbox', { name: 'Name or email' }), { target: { value: guest.email } });
    fireEvent.click(await screen.findByRole('button', { name: 'Check in Đặng Guest' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/eligible/i);
    expect(screen.queryByRole('button', { name: 'Check in Đặng Guest' })).not.toBeInTheDocument();
    expect(screen.getByText(pending.email)).toBeVisible();
    await waitFor(() => expect(search).toHaveBeenCalledTimes(2));
    expect(search).toHaveBeenLastCalledWith(guest.email);
    expect(await screen.findByText('Revoked')).toBeVisible();
    expect(screen.queryByText(pending.email)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Check in Đặng Guest' })).not.toBeInTheDocument();
    expect(vibrate).toHaveBeenCalledWith([110, 60, 110]);
  });

  it.each([
    { scenario: 'a network failure', error: new ApiError({ status: 0, code: 'network_error', description: 'Connection failed' }) },
    { scenario: 'an interrupted response body', error: new TypeError('Response body interrupted') },
  ])('lets the desk retry the same guest after $scenario', async ({ error }) => {
    const { admit, search } = setupSearch();
    admit.mockRejectedValueOnce(error);
    openPage();
    fireEvent.click(await screen.findByRole('button', { name: 'Express' }));
    fireEvent.change(screen.getByRole('searchbox', { name: 'Name or email' }), { target: { value: guest.email } });
    const button = await screen.findByRole('button', { name: 'Check in Đặng Guest' });
    fireEvent.click(button);
    expect(await screen.findByRole('alert')).toHaveTextContent(/result not confirmed/i);
    expect(button).toBeEnabled();
    expect(search).toHaveBeenCalledTimes(1);
    fireEvent.click(button);
    expect(await screen.findByText(/Đặng Guest checked in at/)).toBeVisible();
    expect(admit).toHaveBeenCalledTimes(2);
  });

  it('uses the same guest search in the mobile drawer and hides results offline', async () => {
    const { search, admit } = setupSearch();
    vi.stubGlobal('innerWidth', 390);
    openPage();
    fireEvent.click(await screen.findByRole('button', { name: /enter ticket code.*find guest/i }));
    const input = await screen.findByRole('searchbox', { name: 'Name or email' });
    const drawer = within(input.closest('dialog')!);
    expect(input).toHaveClass('min-h-control-lg');
    expect(drawer.getByRole('button', { name: 'Paste' })).toHaveClass('min-h-control-lg');
    expect(drawer.getByRole('button', { name: 'Clear' })).toHaveClass('min-h-control-lg');
    fireEvent.change(input, { target: { value: 'dang' } });
    await screen.findByText(guest.email);
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    fireEvent(window, new Event('offline'));
    expect(await screen.findByText('Guest search needs a connection.')).toBeVisible();
    expect(screen.queryByText(guest.email)).not.toBeInTheDocument();
    expect(screen.getByRole('searchbox', { name: 'Name or email' })).toBeDisabled();
    expect(search).toHaveBeenCalledTimes(1);
    expect(admit).not.toHaveBeenCalled();
  });
});
