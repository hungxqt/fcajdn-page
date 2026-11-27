import { StrictMode } from 'react';
import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, apiFetch } from '../../../lib/api';
import { CheckInProgress } from './CheckInProgress';

vi.mock('../../../lib/api', async (importOriginal) => ({
  ...await importOriginal<typeof import('../../../lib/api')>(),
  apiFetch: vi.fn(),
}));

const summary = { checked_in_attendees: 39, confirmed_attendees: 120, checked_in_speakers: 3, approved_speakers: 5 };
const progressText = 'Checked in: 39/120 guests · 3/5 speakers';
const getProgress = vi.mocked(apiFetch);
const meter = () => screen.getByRole('progressbar', { name: 'Total check-in progress' });
const tick = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const flush = () => act(async () => { await Promise.resolve(); });

describe('check-in progress', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    getProgress.mockReset().mockResolvedValue(summary);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('renders both role counts and polls once every 18 seconds while visible', async () => {
    const view = render(<StrictMode><CheckInProgress eventId="event-1" revision={0} browserOffline={false} /></StrictMode>);
    expect(screen.getByRole('status')).toHaveTextContent('Loading check-in progress');
    await flush();
    expect(screen.getByText(progressText)).toBeInTheDocument();
    expect(meter()).toHaveAttribute('value', '42');
    expect(meter()).toHaveAttribute('max', '125');
    expect(getProgress).toHaveBeenCalledExactlyOnceWith(
      '/api/v1/admin/events/event-1/check-ins/progress',
      expect.objectContaining({ signal: expect.any(AbortSignal), retryOnTransient: false }),
    );

    await tick(17_999);
    expect(getProgress).toHaveBeenCalledTimes(1);
    await tick(1);
    expect(getProgress).toHaveBeenCalledTimes(2);

    vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    document.dispatchEvent(new Event('visibilitychange'));
    await tick(54_000);
    view.rerender(<StrictMode><CheckInProgress eventId="event-1" revision={1} browserOffline={false} /></StrictMode>);
    expect(getProgress).toHaveBeenCalledTimes(2);

    vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange'));
    await flush();
    expect(getProgress).toHaveBeenCalledTimes(3);

    view.unmount();
    await tick(18_000);
    expect(getProgress).toHaveBeenCalledTimes(3);
    expect(getProgress.mock.calls[2][1]?.signal?.aborted).toBe(true);
  });

  it('coalesces refreshes during a pending request without overlap', async () => {
    let resolve!: (value: typeof summary) => void;
    getProgress.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
    const view = render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await tick(36_000);
    expect(getProgress).toHaveBeenCalledTimes(1);
    view.rerender(<CheckInProgress eventId="event-1" revision={1} browserOffline={false} />);
    view.rerender(<CheckInProgress eventId="event-1" revision={2} browserOffline={false} />);
    expect(getProgress).toHaveBeenCalledTimes(1);

    getProgress.mockResolvedValueOnce({ ...summary, checked_in_attendees: 41 });
    await act(async () => resolve(summary));
    await tick(0);
    expect(getProgress).toHaveBeenCalledTimes(2);
    expect(screen.getByText('Checked in: 41/120 guests · 3/5 speakers')).toBeInTheDocument();
  });

  it('retains the last counts on errors and returns to 18 seconds after recovering', async () => {
    const unavailable = new ApiError({ status: 503, code: 'http_503', description: 'Unavailable' });
    getProgress.mockResolvedValueOnce(summary).mockRejectedValueOnce(unavailable).mockRejectedValueOnce(unavailable);
    render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await flush();
    await tick(18_000);
    expect(screen.getByText(progressText)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Update delayed');

    await tick(35_999);
    expect(getProgress).toHaveBeenCalledTimes(2);
    await tick(1);
    expect(getProgress).toHaveBeenCalledTimes(3);
    await tick(71_999);
    expect(getProgress).toHaveBeenCalledTimes(3);
    await tick(1);
    expect(getProgress).toHaveBeenCalledTimes(4);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    await tick(18_000);
    expect(getProgress).toHaveBeenCalledTimes(5);
  });

  it('times out a stalled response body and resumes polling after backoff', async () => {
    const { apiFetch: actualApiFetch } = await vi.importActual<typeof import('../../../lib/api')>('../../../lib/api');
    getProgress.mockImplementation(actualApiFetch);
    const fetchMock = vi.spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response(JSON.stringify(summary)))
      .mockImplementationOnce(async (_url, options) => {
        const signal = options?.signal;
        if (!signal) throw new Error('Expected a request abort signal');
        const body = new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode('{"checked_in_attendees":'));
            signal.addEventListener('abort', () => controller.error(signal.reason), { once: true });
          },
        });
        return new Response(body);
      })
      .mockResolvedValueOnce(new Response(JSON.stringify({ ...summary, checked_in_attendees: 40 })));

    render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await flush();
    expect(screen.getByText(progressText)).toBeInTheDocument();
    await tick(18_000);
    const stalledSignal = fetchMock.mock.calls[1][1]?.signal;
    await tick(9_999);
    expect(stalledSignal?.aborted).toBe(false);
    await tick(1);
    expect(stalledSignal?.aborted).toBe(true);
    expect(screen.getByRole('status')).toHaveTextContent('Update delayed');
    expect(screen.getByText(progressText)).toBeInTheDocument();

    await tick(35_999);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    await tick(1);
    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(screen.getByText('Checked in: 40/120 guests · 3/5 speakers')).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('honors server backoff when refreshes arrive during and after a failed request', async () => {
    let reject!: (reason: ApiError) => void;
    getProgress.mockReturnValueOnce(new Promise((_, fail) => { reject = fail; }));
    const view = render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await flush();
    view.rerender(<CheckInProgress eventId="event-1" revision={1} browserOffline={false} />);
    await act(async () => reject(new ApiError({
      status: 429, code: 'rate_limited', description: 'Too many requests', retryAfterSeconds: 90,
    })));

    await tick(45_000);
    document.dispatchEvent(new Event('visibilitychange'));
    view.rerender(<CheckInProgress eventId="event-1" revision={2} browserOffline={false} />);
    await tick(44_999);
    expect(getProgress).toHaveBeenCalledTimes(1);
    await tick(1);
    expect(getProgress).toHaveBeenCalledTimes(2);
    expect(screen.getByText(progressText)).toBeInTheDocument();
  });

  it('keeps the last counts offline, skips polls and reloads on reconnect', async () => {
    const view = render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await flush();
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    window.dispatchEvent(new Event('offline'));
    view.rerender(<CheckInProgress eventId="event-1" revision={1} browserOffline />);
    expect(screen.getByText(progressText)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Offline');
    await tick(36_000);
    expect(getProgress).toHaveBeenCalledTimes(1);

    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    window.dispatchEvent(new Event('online'));
    view.rerender(<CheckInProgress eventId="event-1" revision={1} browserOffline={false} />);
    await flush();
    expect(getProgress).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('shows a network failure as offline and clears the counts if access is revoked', async () => {
    getProgress
      .mockResolvedValueOnce(summary)
      .mockRejectedValueOnce(new ApiError({ status: 0, code: 'network_error', description: 'Network unavailable' }))
      .mockRejectedValueOnce(new ApiError({ status: 403, code: 'forbidden', description: 'Forbidden' }));
    render(<CheckInProgress eventId="event-1" revision={0} browserOffline={false} />);
    await flush();
    await tick(18_000);
    expect(screen.getByText(progressText)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Offline');
    await tick(36_000);
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Check-in progress unavailable');
  });
});
