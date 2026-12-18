import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { RealtimeProvider } from '../../context/RealtimeContext';
import { eventStreamManager } from '../../lib/eventStream';
import * as realtimeApi from '../../lib/realtimeApi';
import { useRealtimeDirtyNotice } from '../useRealtimeDirtyNotice';

class MockNoticeEventSource {
  static latest: MockNoticeEventSource | null = null;
  readyState = 0;
  onopen: ((ev: Event) => unknown) | null = null;
  onerror: ((ev: Event) => unknown) | null = null;
  private listeners = new Map<string, Set<EventListener>>();
  close = vi.fn(() => {
    this.readyState = 2;
  });

  constructor() {
    MockNoticeEventSource.latest = this;
  }

  addEventListener(type: string, listener: EventListener): void {
    let set = this.listeners.get(type);
    if (!set) {
      set = new Set();
      this.listeners.set(type, set);
    }
    set.add(listener);
  }

  triggerOpen(): void {
    this.readyState = 1;
    this.onopen?.(new Event('open'));
  }

  emitInvalidate(topic = 'event:ev1:detail'): void {
    const set = this.listeners.get('invalidate');
    if (!set) return;
    const msg = new MessageEvent('invalidate', {
      data: JSON.stringify({
        event_id: 'msg-1',
        topic,
        module: 'realtime.event_details',
        version: 42,
        timestamp: '2026-12-15T10:30:00Z',
      }),
    });
    for (const listener of set) {
      listener(msg);
    }
  }
}

function Harness({ onReload }: { onReload: () => Promise<string> }) {
  const [serverTitle, setServerTitle] = useState('Original Event');
  const [draftTitle, setDraftTitle] = useState('Original Event');
  const isDirty = draftTitle !== serverTitle;

  const handleSync = async () => {
    const fresh = await onReload();
    setServerTitle(fresh);
    setDraftTitle(fresh);
  };

  const dirtyNotice = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: ['event:ev1:detail'],
    isDirty,
    onCleanUpdate: handleSync,
  });

  return (
    <div>
      <input
        aria-label="Event title"
        value={draftTitle}
        onChange={(e) => setDraftTitle(e.target.value)}
      />
      <RemoteUpdateNotice
        visible={dirtyNotice.hasRemoteUpdate}
        onSyncLatest={() => dirtyNotice.syncNow()}
        onDismiss={dirtyNotice.dismiss}
      />
    </div>
  );
}

describe('useRealtimeDirtyNotice + RemoteUpdateNotice', () => {
  const originalEventSource = globalThis.EventSource;

  beforeEach(() => {
    eventStreamManager.reset();
    MockNoticeEventSource.latest = null;
    globalThis.EventSource = MockNoticeEventSource as unknown as typeof EventSource;
    vi.spyOn(realtimeApi, 'getPublicRealtimeConfig').mockResolvedValue({
      enabled: true,
      version: 1,
      modules: { 'realtime.event_details': true },
    });
  });

  afterEach(() => {
    eventStreamManager.reset();
    globalThis.EventSource = originalEventSource;
    vi.restoreAllMocks();
  });

  it('auto-reloads when clean, preserves unsaved form edits when dirty, and syncs on user confirmation', async () => {
    const user = userEvent.setup();
    const onReload = vi
      .fn<() => Promise<string>>()
      .mockResolvedValueOnce('Clean Remote Title')
      .mockResolvedValueOnce('Updated Remote Title');

    render(
      <RealtimeProvider>
        <Harness onReload={onReload} />
      </RealtimeProvider>,
    );

    await waitFor(() => {
      expect(MockNoticeEventSource.latest).not.toBeNull();
    });
    act(() => {
      MockNoticeEventSource.latest?.triggerOpen();
    });

    // 1. Clean state -> incoming invalidation syncs automatically without banner.
    act(() => {
      MockNoticeEventSource.latest?.emitInvalidate();
    });
    await waitFor(() => {
      expect(screen.getByLabelText('Event title')).toHaveValue('Clean Remote Title');
    });
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('status')).toBeNull();

    // 2. Dirty state -> incoming invalidation shows non-destructive notice and preserves user edits.
    const input = screen.getByLabelText('Event title');
    await user.clear(input);
    await user.type(input, 'Unsaved Moderator Edit');
    expect(input).toHaveValue('Unsaved Moderator Edit');

    act(() => {
      MockNoticeEventSource.latest?.emitInvalidate();
    });

    expect(await screen.findByText(/New updates available/i)).toBeInTheDocument();
    expect(
      screen.getByText(/This data was updated elsewhere while you were editing\./i),
    ).toBeInTheDocument();
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(input).toHaveValue('Unsaved Moderator Edit');

    // 3. Explicit Sync loads newest state and clears the notice.
    await user.click(screen.getByRole('button', { name: /Sync latest/i }));
    await waitFor(() => {
      expect(screen.getByLabelText('Event title')).toHaveValue('Updated Remote Title');
    });
    expect(screen.queryByText(/New updates available/i)).toBeNull();
    expect(onReload).toHaveBeenCalledTimes(2);
  });
});
