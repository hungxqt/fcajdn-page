import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminCheckInView } from './AdminCheckInView';
import { useAdminCheckIn } from './useAdminCheckIn';
import { ApiError } from '../../../lib/api';
import { useEventStream } from '../../../hooks/useEventStream';

vi.mock('../../../hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

const mocks = vi.hoisted(() => ({
  apiFetch: vi.fn(),
  authUser: vi.fn(),
  listEvents: vi.fn(),
  loadPack: vi.fn(),
  pendingSummary: vi.fn(),
  listPending: vi.fn(),
  quarantined: vi.fn(),
  verify: vi.fn(),
  sync: vi.fn(),
  scannerStart: vi.fn(),
  scannerStop: vi.fn(),
  toggleFlash: vi.fn(),
  decode: vi.fn<(payload: string) => void>(),
}));

vi.mock('../../../components/admin/useSafeAuthUser', () => ({ useSafeAuthUser: mocks.authUser }));
vi.mock('../../../lib/api', async (importOriginal) => ({
  ...await importOriginal<typeof import('../../../lib/api')>(),
  apiFetch: mocks.apiFetch,
  syncEventCheckIns: mocks.sync,
}));
// The v2 store (ADR-multi-account 3.10): the desk's own pending check-ins come from the owner-scoped
// summary, and the sync goes through `offlineSync` (D11 rewrite of the v1 outbox mocks).
vi.mock('../../../lib/offlineCheckInStore', async (importOriginal) => ({
  ...await importOriginal<typeof import('../../../lib/offlineCheckInStore')>(),
  loadOfflinePack: mocks.loadPack,
  getOwnPendingSummary: mocks.pendingSummary,
  listOwnPending: mocks.listPending,
  listOwnQuarantined: mocks.quarantined,
  verifyOfflineCredential: mocks.verify,
  applySyncResults: vi.fn().mockResolvedValue(null),
  getOfflineOwner: () => '5a0f3c1e-8d2b-4f6a-9c7e-1b2d3e4f5a6b',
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

function CheckInHistoryProbe() {
  const { history, historyLoading, setHistoryPage } = useAdminCheckIn();
  return (
    <>
      <button type="button" onClick={() => setHistoryPage(2)}>Show next history page</button>
      {historyLoading ? <p role="status">Loading history</p> : null}
      <p>{history && 'page' in history.meta ? 'History page ' + history.meta.page : null}</p>
    </>
  );
}

function openPage(query = '?event_id=event-1') {
  return render(<MemoryRouter initialEntries={['/admin/check-in' + query]}><Page /></MemoryRouter>);
}

function expectListPages(...pages: number[]) {
  expect(mocks.listEvents.mock.calls).toEqual(pages.map((page) => [
    expect.objectContaining({ page, sort: 'check_in_priority' }),
  ]));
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

/** The signed-in account's own queued check-ins of event-1 (owner-scoped store, v2). */
function queueOffline(entries: Array<{ ticket_id: string; method: string; scanned_at: string }>) {
  const syncClosesAt = new Date(Date.parse(event.ends_at) + 86_400_000).toISOString();
  mocks.pendingSummary.mockResolvedValue({
    count: entries.length,
    syncClosesAt: entries.length > 0 ? syncClosesAt : null,
    events: entries.length > 0 ? [{ eventId: event.id, count: entries.length, syncClosesAt }] : [],
  });
  mocks.listPending.mockResolvedValue(entries.map((entry, index) => ({
    entryId: `entry-${index}`,
    eventId: event.id,
    queuedAt: entry.scanned_at,
    syncClosesAt,
    ticketId: entry.ticket_id,
    ticketCodeHash: '0'.repeat(64),
    method: entry.method,
    scannedAt: entry.scanned_at,
  })));
}

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  vi.stubGlobal('innerWidth', 1024);
  events = [event];
  mocks.loadPack.mockResolvedValue(null);
  queueOffline([]);
  mocks.quarantined.mockResolvedValue({ count: 0, events: [] });
  post.mockResolvedValue(response);
  mocks.listEvents.mockImplementation(() => Promise.resolve(eventPage(events)));
  mocks.apiFetch.mockImplementation((url, options) => {
    if (options?.method === 'POST') return post(options.body);
    if (url === '/api/v1/admin/events' || url === '/api/v1/me/staff-events') {
      return mocks.listEvents(options?.query);
    }
    if (url === '/api/v1/events/event-1' || url === '/api/v1/me/staff-events/event-1') return Promise.resolve(event);
    const eventDetail = events.find((item) => url === `/api/v1/events/${item.id}`);
    if (eventDetail) return Promise.resolve(eventDetail);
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
  it('refreshes check-in history silently and keeps a pending page change visible', async () => {
    const fallbackFetch = mocks.apiFetch.getMockImplementation()!;
    const historyRequests: Array<{ page: number; resolve: (data: unknown) => void }> = [];
    mocks.apiFetch.mockImplementation((url, options) => {
      if (!url.endsWith('/check-ins')) return fallbackFetch(url, options);
      return new Promise((resolve) => {
        historyRequests.push({ page: options.query.page, resolve });
      });
    });
    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=event-1']}>
        <CheckInHistoryProbe />
      </MemoryRouter>,
    );
    const historyPage = (page: number) => ({ ...eventPage([], page, 2, 21), summary: {} });
    await waitFor(() => expect(historyRequests).toHaveLength(1));
    await act(async () => historyRequests[0].resolve(historyPage(1)));
    expect(screen.getByText('History page 1')).toBeInTheDocument();

    const stream = () => vi.mocked(useEventStream).mock.calls
      .filter(([options]) => options.topics.includes('event:event-1:checkins')).pop()![0];
    await act(async () => stream().onEvent([]));
    expect(screen.queryByText('Loading history')).not.toBeInTheDocument();
    expect(historyRequests.map(({ page }) => page)).toEqual([1, 1]);

    fireEvent.click(screen.getByRole('button', { name: 'Show next history page' }));
    await waitFor(() => expect(historyRequests).toHaveLength(3));
    expect(screen.getByText('Loading history')).toBeInTheDocument();
    await act(async () => stream().onEvent([]));
    expect(historyRequests.map(({ page }) => page)).toEqual([1, 1, 2, 2]);
    await act(async () => historyRequests[3].resolve(historyPage(2)));
    expect(screen.queryByText('Loading history')).not.toBeInTheDocument();
    expect(screen.getByText('History page 2')).toBeInTheDocument();
  });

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
    queueOffline([{ ticket_id: nextPayload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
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
    await screen.findByText('Scanning for QR code...');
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
    queueOffline([{ ticket_id: payload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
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

  it('uses the manual entry inset on the scanner, event details, and history', async () => {
    openPage();
    const manual = await screen.findByRole('complementary', { name: 'Manual entry' });
    expect(manual).toHaveClass('p-6');
    for (const name of ['Scan QR code', event.title, 'Check-in history']) {
      const card = screen.getByRole('region', { name });
      expect(card).toHaveClass('p-6');
      expect(card).not.toHaveClass('p-3');
      expect(card).not.toHaveClass('sm:p-6');
      expect(card).not.toHaveClass('max-sm:p-3');
    }
  });

  it('keeps the event title and change control in one card and restores focus when the chooser closes', async () => {
    openPage();
    const title = await screen.findByRole('heading', { name: event.title });
    const info = within(title.closest('section')!);
    expect(screen.getAllByText(event.title)).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 1, name: 'Event check-in' })).toHaveClass('sr-only');
    expect(screen.queryByText(/Scan tickets, confirm results/)).not.toBeInTheDocument();
    expect(info.getByText('Published')).toBeInTheDocument();
    expect(info.getByText('Event time')).toBeInTheDocument();
    expect(info.getByText('Check-in window')).toBeInTheDocument();
    expect(info.queryByRole('link', { name: 'Event details' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Scan QR with camera/i })).toBeEnabled();

    const change = info.getByRole('button', { name: 'Change event' });
    fireEvent.click(change);
    const search = await screen.findByRole('searchbox', { name: 'Search check-in events' });
    await waitFor(() => expect(search).toHaveFocus());
    fireEvent.click(screen.getByRole('button', { name: 'Collapse' }));
    await waitFor(() => expect(change).toHaveFocus());
    expect(search).not.toBeInTheDocument();
  });

  it('prioritizes two open gates, then upcoming gates, while keeping event history reachable', async () => {
    const upcoming = (hours: number) => ({
      ...event,
      id: `future-${hours}`,
      title: `Future event ${hours}`,
      starts_at: new Date(Date.parse(event.starts_at) + hours * 3_600_000).toISOString(),
      ends_at: new Date(Date.parse(event.ends_at) + hours * 3_600_000).toISOString(),
    });
    events = [{ ...event, id: 'event-2', title: 'Other event' }, event, upcoming(4), upcoming(10), ...pastEvents(1)];
    openPage('');
    const list = within(await screen.findByRole('region', { name: 'Event choices' }));
    expect(list.getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual([
      'Select Other event', 'Select Gate event', 'Select Future event 4', 'Select Future event 10', 'Select Past event 0',
    ]);
    expect(list.getByRole('button', { name: 'Select Other event' })).toHaveAccessibleDescription(/Check-in open Opened/);
    expect(list.getByRole('button', { name: 'Select Future event 4' })).toHaveAccessibleDescription(/Check-in upcoming Opens/);
    expect(screen.queryByRole('button', { name: 'Express' })).not.toBeInTheDocument();
    const past = list.getByRole('button', { name: 'Select Past event 0' });
    expect(past).toHaveAccessibleDescription(/Completed/);
    fireEvent.click(past);
    expect(await screen.findByRole('heading', { name: 'Past event 0' })).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('shows open gates on the first page and keeps upcoming gates reachable', async () => {
    const future = Array.from({ length: 20 }, (_, index) => ({
      ...event,
      id: `future-${index}`,
      title: `Future event ${index}`,
      starts_at: new Date(Date.parse(event.starts_at) + (index + 1) * 86_400_000).toISOString(),
      ends_at: new Date(Date.parse(event.ends_at) + (index + 1) * 86_400_000).toISOString(),
    }));
    const gates = [event, { ...event, id: 'event-2', title: 'Other gate' }];
    mocks.listEvents.mockResolvedValueOnce(eventPage([...gates, ...future.slice(0, 18)], 1, 2, 22))
      .mockResolvedValueOnce(eventPage(future.slice(18), 2, 2, 22));
    openPage('');

    const gate = await screen.findByRole('button', { name: 'Select Gate event' });
    expect(gate).toHaveAccessibleDescription(/Check-in open/);
    const choices = within(screen.getByRole('region', { name: 'Event choices' }));
    expect(choices.getAllByRole('button').slice(0, 2)).toEqual([gate, choices.getByRole('button', { name: 'Select Other gate' })]);
    expect(screen.queryByRole('button', { name: 'Change event' })).not.toBeInTheDocument();
    const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
    fireEvent.click(within(top).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('button', { name: 'Select Future event 18' })).toHaveAccessibleDescription(/Check-in upcoming/);
    expect(screen.queryByRole('button', { name: 'Select Gate event' })).not.toBeInTheDocument();
    expect(within(top).getByText(/Page 2 of 2/)).toBeInTheDocument();
    expectListPages(1, 2);
  });

  it('uses both event pagers and moves focus to the heading when the bottom pager loads a page', async () => {
    vi.useFakeTimers();
    vi.stubGlobal('innerWidth', 390);
    const events = pastEvents(41);
    let resolvePageTwo!: (page: ReturnType<typeof eventPage>) => void;
    const pageTwo = new Promise<ReturnType<typeof eventPage>>((resolve) => { resolvePageTwo = resolve; });
    mocks.listEvents.mockResolvedValueOnce(eventPage(events.slice(0, 20), 1, 3, 41))
      .mockReturnValueOnce(pageTwo)
      .mockResolvedValueOnce(eventPage(events.slice(40), 3, 3, 41));
    await act(async () => { openPage(''); });
    expect(screen.getByRole('button', { name: 'Select Past event 0' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Select Past event 0' })).toHaveAccessibleDescription(/Completed/);
    const heading = screen.getByRole('heading', { name: 'Choose event' });
    expect(screen.getByRole('heading', { level: 1, name: 'Event check-in' })).not.toHaveClass('sr-only');
    expect(screen.getByText(/Scan tickets, confirm results/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change event' })).not.toBeInTheDocument();
    const scrollIntoView = vi.fn();
    heading.scrollIntoView = scrollIntoView;

    const list = screen.getByRole('region', { name: 'Event choices' });
    const pagers = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(pagers).toHaveLength(2);
    const [top, bottom] = pagers;
    expect(list).toHaveClass('max-h-96', 'overflow-y-auto');
    expect(top.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(list.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    list.scrollTop = 200;
    const next = within(bottom).getByRole('button', { name: 'Next' });
    next.focus();
    await act(async () => { fireEvent.click(next); });

    // Hold the response past the search debounce to catch a stale reset to page one.
    await act(async () => { await vi.advanceTimersByTimeAsync(300); });
    expectListPages(1, 2);
    expect(next).toHaveFocus();
    expect(scrollIntoView).not.toHaveBeenCalled();

    await act(async () => { resolvePageTwo(eventPage(events.slice(20, 40), 2, 3, 41)); });
    vi.useRealTimers();
    expect(await screen.findByRole('button', { name: 'Select Past event 20' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Event choices' }).scrollTop).toBe(0);
    expect(within(top).getByText(/Page 2 of 3/)).toBeInTheDocument();
    expect(within(bottom).getByText(/Page 2 of 3/)).toBeInTheDocument();
    await waitFor(() => expect(heading).toHaveFocus());
    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });

    fireEvent.click(within(top).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('button', { name: 'Select Past event 40' })).toBeInTheDocument();
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
    expectListPages(1, 2, 3);
  });

  it('keeps both pagers available after a failed page change and supports going back or retrying', async () => {
    const history = pastEvents(41);
    const first = eventPage(history.slice(0, 20), 1, 3, 41);
    const second = eventPage(history.slice(20, 40), 2, 3, 41);
    const failure = new ApiError({ status: 504, code: 'http_504', description: 'Timeout' });
    mocks.listEvents.mockResolvedValueOnce(first)
      .mockRejectedValueOnce(failure)
      .mockResolvedValueOnce(first)
      .mockRejectedValueOnce(failure)
      .mockResolvedValueOnce(second);
    openPage('');
    await screen.findByRole('button', { name: 'Select Past event 0' });
    const heading = screen.getByRole('heading', { name: 'Choose event' });
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });

    const topNext = within(top).getByRole('button', { name: 'Next' });
    topNext.focus();
    fireEvent.click(topNext);
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load page 2.');
    expect(topNext).toHaveFocus();
    expect(screen.getAllByRole('navigation', { name: 'Pagination' })).toEqual([top, bottom]);
    expect(screen.queryByRole('region', { name: 'Event choices' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Back to page 1' }));
    expect(await screen.findByRole('button', { name: 'Select Past event 0' })).toBeInTheDocument();
    expect(heading).toHaveFocus();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    const bottomNext = within(bottom).getByRole('button', { name: 'Next' });
    bottomNext.focus();
    fireEvent.click(bottomNext);
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load page 2.');
    expect(bottomNext).toHaveFocus();
    const retry = screen.getByRole('button', { name: 'Retry' });
    retry.focus();
    fireEvent.click(retry);
    expect(await screen.findByRole('button', { name: 'Select Past event 20' })).toBeInTheDocument();
    expect(heading).toHaveFocus();
    expect(within(top).getByText(/Page 2 of 3/)).toBeInTheDocument();
    expect(within(bottom).getByText(/Page 2 of 3/)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expectListPages(1, 2, 1, 2, 2);
    const queries = mocks.listEvents.mock.calls;
    expect(queries[4]).toEqual(queries[3]);
  });

  it('clears published choices while the completed filter loads and retries with that filter', async () => {
    const upcoming = {
      ...event,
      starts_at: new Date(Date.parse(event.starts_at) + 86_400_000).toISOString(),
      ends_at: new Date(Date.parse(event.ends_at) + 86_400_000).toISOString(),
    };
    const history = pastEvents(1);
    events = [upcoming, ...history];
    let rejectCompleted!: (reason: Error) => void;
    const completedPage = new Promise<ReturnType<typeof eventPage>>((_, reject) => { rejectCompleted = reject; });
    mocks.listEvents.mockResolvedValueOnce(eventPage([upcoming, ...history]))
      .mockResolvedValueOnce(eventPage([upcoming]))
      .mockReturnValueOnce(completedPage)
      .mockResolvedValueOnce(eventPage(history));
    openPage('');
    await screen.findByRole('button', { name: 'Select Past event 0' });
    const filter = screen.getByRole('combobox', { name: 'Filter by event status' });

    filter.focus();
    fireEvent.change(filter, { target: { value: 'published' } });
    await screen.findByRole('button', { name: 'Select Gate event' });
    expect(screen.queryByRole('button', { name: 'Select Past event 0' })).not.toBeInTheDocument();

    fireEvent.change(filter, { target: { value: 'completed' } });
    expect(screen.getByText('Loading events...')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Select Gate event' })).not.toBeInTheDocument();
    expect(filter).toHaveFocus();
    await act(async () => rejectCompleted(new ApiError({ status: 504, code: 'http_504', description: 'Timeout' })));
    expect(screen.getByRole('alert')).toHaveTextContent('Could not load events.');

    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    const completed = await screen.findByRole('button', { name: 'Select Past event 0' });
    expect(filter).toHaveValue('completed');
    const queries = mocks.listEvents.mock.calls;
    expect(queries[2]).toEqual([expect.objectContaining({ status: 'completed', page: 1, sort: 'check_in_priority' })]);
    expect(queries[3]).toEqual(queries[2]);
    fireEvent.click(completed);
    expect(await screen.findByRole('heading', { name: 'Past event 0' })).toBeInTheDocument();
  });

  it('clears choices during the search debounce and ignores a superseded page response', async () => {
    vi.useFakeTimers();
    const history = pastEvents(41);
    let resolvePageTwo!: (page: ReturnType<typeof eventPage>) => void;
    const pageTwo = new Promise<ReturnType<typeof eventPage>>((resolve) => { resolvePageTwo = resolve; });
    mocks.listEvents.mockResolvedValueOnce(eventPage(history.slice(0, 20), 1, 3, 41))
      .mockReturnValueOnce(pageTwo)
      .mockResolvedValueOnce(eventPage([history[10]]));
    await act(async () => { openPage(''); });
    const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
    await act(async () => { fireEvent.click(within(top).getByRole('button', { name: 'Next' })); });
    const search = screen.getByRole('searchbox', { name: 'Search check-in events' });
    search.focus();
    fireEvent.change(search, { target: { value: 'Past event 10' } });
    expect(screen.queryByRole('region', { name: 'Event choices' })).not.toBeInTheDocument();
    expect(search).toHaveFocus();
    expectListPages(1, 2);

    await act(async () => vi.advanceTimersByTimeAsync(250));
    expect(mocks.listEvents).toHaveBeenLastCalledWith(expect.objectContaining({
      q: 'Past event 10', page: 1, sort: 'check_in_priority',
    }));
    await act(async () => resolvePageTwo(eventPage(history.slice(20, 40), 2, 3, 41)));
    const choices = within(screen.getByRole('region', { name: 'Event choices' }));
    expect(choices.getAllByRole('button')).toEqual([choices.getByRole('button', { name: 'Select Past event 10' })]);
    expect(search).toHaveFocus();
    expectListPages(1, 2, 1);
  });

  it('leaves the first page selectable when proving uniqueness would require multiple additional pages', async () => {
    const history = pastEvents(40);
    events = [event, ...history];
    mocks.listEvents.mockResolvedValueOnce(eventPage([event, ...history.slice(0, 19)], 1, 3, 41))
      .mockResolvedValueOnce(eventPage(history.slice(19, 39), 2, 3, 41))
      .mockResolvedValueOnce(eventPage(history.slice(39), 3, 3, 41))
      .mockResolvedValueOnce(eventPage(history.slice(0, 20), 1, 2, history.length));
    openPage('');

    expect(await screen.findByRole('button', { name: 'Select Gate event' })).toBeInTheDocument();
    expectListPages(1);
    expect(screen.queryByRole('button', { name: 'Express' })).not.toBeInTheDocument();
    const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
    const next = within(top).getByRole('button', { name: 'Next' });
    fireEvent.click(next);
    await within(top).findByText(/Page 2 of 3/);
    fireEvent.click(next);
    expect(await screen.findByRole('button', { name: 'Select Past event 39' }))
      .toHaveAccessibleDescription(/Completed/);
    expect(within(top).getByText(/Page 3 of 3/)).toBeInTheDocument();
    expect(next).toBeDisabled();
    expectListPages(1, 2, 3);

    fireEvent.change(screen.getByRole('combobox', { name: 'Filter by event status' }), { target: { value: 'completed' } });
    const past = await screen.findByRole('button', { name: 'Select Past event 0' });
    const [filteredTop] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(within(filteredTop).getByText(/Page 1 of 2/)).toBeInTheDocument();
    expect(mocks.apiFetch).toHaveBeenCalledWith('/api/v1/admin/events', expect.objectContaining({
      query: expect.objectContaining({ status: 'completed', page: 1 }),
    }));
    fireEvent.click(past);
    expect(await screen.findByRole('heading', { name: 'Past event 0' })).toBeInTheDocument();
  });

  it('updates a chooser badge at both window boundaries without reordering the server page', async () => {
    vi.useFakeTimers();
    const now = Date.now();
    const upcoming = {
      ...event,
      id: 'boundary-event',
      title: 'Boundary gate',
      starts_at: new Date(now + 7_201_000).toISOString(),
      ends_at: new Date(now + 7_202_000).toISOString(),
    };
    const [closed] = pastEvents(1);
    mocks.listEvents.mockResolvedValueOnce(eventPage([upcoming, closed], 1, 1, 2));
    await act(async () => { openPage(''); });

    const region = screen.getByRole('region', { name: 'Event choices' });
    const option = within(region).getByRole('button', { name: 'Select Boundary gate' });
    expect(option).toHaveAccessibleDescription(/Check-in upcoming/);
    await act(async () => vi.advanceTimersByTimeAsync(1_000));
    expect(option).toHaveAccessibleDescription(/Check-in open/);
    await act(async () => vi.advanceTimersByTimeAsync(7_201_000));
    expect(option).toHaveAccessibleDescription(/Check-in closed/);
    expect(within(region).getAllByRole('button')[0]).toBe(option);
    expectListPages(1);
  });

  it('keeps the chooser usable when the optional second page fails', async () => {
    mocks.listEvents.mockResolvedValueOnce(eventPage([event, ...pastEvents(19)], 1, 2, 21))
      .mockRejectedValueOnce(new ApiError({ status: 504, code: 'http_504', description: 'Timeout' }));
    openPage('');

    const option = await screen.findByRole('button', { name: 'Select Gate event' });
    expectListPages(1, 2);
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
    expectListPages(1, 2);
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

describe('offline records of the signed-in account', () => {
  it('shows the own waiting records with their deadline and a Discard entry point', async () => {
    queueOffline([{ ticket_id: payload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
    openPage();
    expect(await screen.findByText(/^1 check-in recorded offline is waiting to sync \(until /)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Sync 1 offline check-ins' })).toBeEnabled();
    fireEvent.click(screen.getByRole('button', { name: 'Discard check-ins' }));
    expect(await screen.findByRole('dialog', { name: 'Discard check-ins recorded offline?' })).toBeInTheDocument();
  });

  it('MA-T13-27: quarantined check-ins show only their count and offer no Discard', async () => {
    mocks.quarantined.mockResolvedValue({ count: 2, events: [{ eventId: event.id, count: 2 }] });
    openPage();
    expect(await screen.findByText('2 check-ins could not be read and cannot be synced.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Discard check-ins' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Sync \d+ offline check-ins/ })).toBeNull();
  });
});

describe('closed check-in desk', () => {
  it('opens and closes admission at the window boundaries while the desk stays mounted', async () => {
    vi.useFakeTimers();
    const now = Date.now();
    const defaultFetch = mocks.apiFetch.getMockImplementation()!;
    const selected = {
      ...event,
      starts_at: new Date(now + 7_201_000).toISOString(),
      ends_at: new Date(now + 7_202_000).toISOString(),
    };
    mocks.apiFetch.mockImplementation((url, options) => url === '/api/v1/events/event-1'
      ? Promise.resolve(selected)
      : defaultFetch(url, options));
    await act(async () => { openPage(); });

    expect(screen.getByText('Check-in has not opened yet.')).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(1_000));
    expect(screen.getByRole('button', { name: 'Express' })).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(7_201_000));
    expect(screen.getByText('The check-in window has closed.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Express' })).toBeNull();
  });

  it('keeps cached dates intact and allows queued check-ins to sync after admission closes', async () => {
    const defaultFetch = mocks.apiFetch.getMockImplementation()!;
    mocks.apiFetch.mockImplementation((url, options) => url === '/api/v1/events/event-1'
      ? Promise.resolve({ ...event, status: 'completed' })
      : defaultFetch(url, options));
    mocks.loadPack.mockResolvedValue({
      summary: { eventId: event.id, totalEntries: 1, downloadedAt: event.starts_at, syncClosesAt: event.ends_at },
    });
    queueOffline([{ ticket_id: nextPayload.slice(4), method: 'qr', scanned_at: event.starts_at }]);
    mocks.sync.mockResolvedValue({ checked_in_count: 1, already_checked_in_count: 0, conflict_count: 0, results: [] });
    openPage();

    const sync = await screen.findByRole('button', { name: 'Sync 1 offline check-ins' });
    const cached = screen.getByText('Cached', { exact: false, selector: 'span' });
    const syncCloses = screen.getByText('Sync closes', { exact: false, selector: 'span' });
    expect(cached).toHaveClass('whitespace-nowrap');
    expect(syncCloses).toHaveClass('whitespace-nowrap');
    expect(cached.querySelector('time')).toHaveAttribute('datetime', event.starts_at);
    expect(syncCloses.querySelector('time')).toHaveAttribute('datetime', event.ends_at);
    fireEvent.click(sync);
    await screen.findByText('1 checked in');
    expect(mocks.sync).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['completed', -3, -2, 'Event has ended. Check-in is closed.'],
    ['cancelled', -1, 1, 'Event was canceled.'],
    ['published', 3, 4, 'Check-in has not opened yet.'],
    ['published', -3, -2, 'The check-in window has closed.'],
  ])('shows only event information and history for %s (%s, %s)', async (status, start, end, notice) => {
    const defaultFetch = mocks.apiFetch.getMockImplementation()!;
    const now = Date.parse('2026-06-24T08:00:00Z');
    vi.spyOn(Date, 'now').mockReturnValue(now);
    const selected = {
      ...event,
      status,
      starts_at: new Date(now + start * 3_600_000).toISOString(),
      ends_at: new Date(now + end * 3_600_000).toISOString(),
    };
    mocks.apiFetch.mockImplementation((url, options) => {
      if (url === '/api/v1/events/event-1' || url === '/api/v1/me/staff-events/event-1') return Promise.resolve(selected);
      if (url === '/api/v1/admin/events/event-1/check-ins') {
        return Promise.resolve({
          data: [], summary: { checked_in_total: 3, checked_in_attendees: 2, checked_in_speakers: 1 },
          meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
        });
      }
      return defaultFetch(url, options);
    });
    openPage();
    const eventInfo = await screen.findByRole('region', { name: event.title });
    const history = await screen.findByRole('region', { name: 'Check-in history' });
    expect(within(eventInfo).getByRole('status')).toHaveTextContent(notice);
    expect(within(eventInfo).getByText('Check-in window').nextElementSibling).toHaveTextContent(/\d{2}\/\d{2}\/2026, .* – \d{2}:\d{2} [AP]M$/);
    expect(within(history).getByText('Total').nextElementSibling).toHaveTextContent('3');
    expect(history.parentElement).toHaveClass('md:col-span-full');
    expect(screen.queryByRole('button', { name: 'Express' })).toBeNull();
    expect(screen.queryByRole('button', { name: /scan qr with camera/i })).toBeNull();
    expect(screen.queryByRole('textbox', { name: 'Ticket code' })).toBeNull();
    expect(screen.queryByRole('searchbox', { name: 'Name or email' })).toBeNull();
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(mocks.apiFetch.mock.calls.some(([url]) => url.endsWith('/check-ins/progress'))).toBe(false);
    expect(screen.queryByRole('button', { name: 'Download offline pack' }) !== null).toBe(start > 0);
  });
});

describe('guest search at the check-in desk', () => {
  const searchPath = '/api/v1/admin/events/event-1/check-in/guests';
  const admitPath = '/api/v1/admin/events/event-1/check-in/participations/guest-1';
  const historyPath = '/api/v1/admin/events/event-1/check-ins';
  const guest = { id: 'guest-1', user_id: 'user-1', name: 'Đặng Guest', email: 'guest@example.test', type: 'attendee', status: 'registered', checked_in_at: null, eligible: true };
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

  it('groups the role filter and pager above the list and resets scroll on page change', async () => {
    const { history } = setupSearch();
    history.mockImplementation((_url: string, { query: { page } }: { query: { page: number } }) => Promise.resolve({
      data: [{ ...response.check_in, ticket_id: response.ticket_id, participant: { ...response.participant, name: `Guest on page ${page}` } }],
      summary: { checked_in_total: 25, checked_in_attendees: 25, checked_in_speakers: 0 },
      meta: { page, page_size: 20, total_pages: 2, total_items: 25 },
    }));
    openPage();
    await screen.findByText('Guest on page 1');
    const panel = within(screen.getByRole('region', { name: 'Check-in history' }));
    const roleFilter = panel.getByRole('combobox', { name: 'Filter check-ins by role' });
    const pager = panel.getByRole('navigation', { name: 'Pagination' });
    expect(roleFilter.parentElement).toContainElement(pager);
    expect(roleFilter.parentElement).toHaveClass(
      'grid', 'grid-cols-1', 'gap-2', 'md:grid-cols-[auto_minmax(0,1fr)]', 'md:items-center',
      '[&>nav]:mt-0!', 'md:[&>nav]:justify-end!',
    );

    const list = panel.getByRole('list', { name: 'Check-ins' });
    list.scrollTop = 200;
    fireEvent.click(within(pager).getByRole('button', { name: 'Next' }));
    await screen.findByText('Guest on page 2');
    expect(screen.getByRole('list', { name: 'Check-ins' }).scrollTop).toBe(0);
  });

  it('right-aligns the timestamp and keeps the full truncated history text in titles', async () => {
    const { history } = setupSearch();
    const staffName = 'Event Check-in Staff Member With A Long Display Name';
    history.mockResolvedValue({
      data: [{
        ...response.check_in,
        checked_in_by: { name: staffName },
        ticket_id: response.ticket_id,
        participant: response.participant,
      }],
      summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
      meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
    });
    openPage();

    const list = await screen.findByRole('list', { name: 'Check-ins' });
    const row = within(list).getByRole('listitem');
    const time = row.querySelector('time');
    const methodAndStaff = `QR code · ${staffName}`;
    const actor = within(row).getByText(methodAndStaff);
    expect(time).toHaveClass('justify-self-end', 'truncate', '@3xl:col-start-4');
    expect(time).toHaveAttribute('title', time?.textContent);
    expect(actor.parentElement).toHaveClass('ui-text-xs', '@3xl:contents!');
    expect(actor).toHaveClass('text-end', 'truncate', '@3xl:col-start-3');
    expect(actor).toHaveAttribute('title', methodAndStaff);
  });

  it.each([true, false])('links history and guest names only for global admins (%s)', async (admin) => {
    mocks.authUser.mockReturnValue({ role: admin ? 'admin' : 'user' });
    const { history } = setupSearch();
    history.mockResolvedValue({
      data: [{ ...response.check_in, ticket_id: response.ticket_id, participant: { ...response.participant, user_id: 'user-2' } }],
      summary: { checked_in_total: 25, checked_in_attendees: 23, checked_in_speakers: 2 },
      meta: { page: 1, page_size: 20, total_pages: 2, total_items: 25 },
    });
    openPage();

    const historyPanel = await screen.findByRole('region', { name: 'Check-in history' });
    const historyName = await within(historyPanel).findByText(response.participant.name);
    const guestPanel = screen.getByRole('region', { name: 'Find guest' });
    fireEvent.change(within(guestPanel).getByRole('searchbox'), { target: { value: 'dang' } });
    const guestName = await within(guestPanel).findByText(guest.name);

    if (admin) {
      expect(historyName).toHaveAttribute('href', '/admin/users/user-2');
      expect(guestName).toHaveAttribute('href', '/admin/users/user-1');
    } else {
      expect(historyName.closest('a')).toBeNull();
      expect(guestName.closest('a')).toBeNull();
    }
    expect(historyName).toHaveAttribute('title', response.participant.name);
    expect(guestPanel).toHaveClass('border-x-0', 'border-b-0');

    const historyList = within(historyPanel).getByRole('list', { name: 'Check-ins' });
    const pager = within(historyPanel).getByRole('navigation', { name: 'Pagination' });
    expect(historyList).toHaveClass('max-h-96', 'overflow-y-auto');
    expect(historyList).toHaveAttribute('tabindex', '0');
    expect(pager.compareDocumentPosition(historyList) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(within(historyPanel).queryByText('Total')).toBeNull();
    expect(screen.getByRole('progressbar', { name: 'Total check-in progress' })).toBeInTheDocument();
  });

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
    const historyRegion = within(screen.getByRole('region', { name: 'Check-in history' }));
    expect(await historyRegion.findByText('Guest search · Staff')).toBeVisible();
    expect(history.mock.calls.length).toBeGreaterThan(historyBeforeAdmission);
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
