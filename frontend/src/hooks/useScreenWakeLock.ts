import { useEffect } from 'react';

/**
 * Keeps the screen on while `active` is true, using the Screen Wake Lock API when the browser has it.
 * The browser drops the lock when the page is hidden, so it is asked for again when the page is visible.
 * Unsupported browsers and refused requests are ignored. The lock is released when `active` turns false
 * or the component unmounts.
 */
export function useScreenWakeLock(active: boolean) {
  useEffect(() => {
    if (!active || typeof navigator === 'undefined' || !('wakeLock' in navigator) || !navigator.wakeLock) {
      return undefined;
    }
    const wakeLock = navigator.wakeLock;
    let sentinel: WakeLockSentinel | null = null;
    let disposed = false;

    const acquire = async () => {
      if (disposed || document.visibilityState !== 'visible' || (sentinel && !sentinel.released)) return;
      try {
        const next = await wakeLock.request('screen');
        if (disposed) {
          void next.release().catch(() => undefined);
          return;
        }
        sentinel = next;
      } catch {
        // Refused (battery saver, no user gesture yet, permissions policy): the page works without it.
      }
    };

    const onVisibility = () => {
      if (document.visibilityState === 'visible') void acquire();
    };

    void acquire();
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      disposed = true;
      document.removeEventListener('visibilitychange', onVisibility);
      if (sentinel && !sentinel.released) void sentinel.release().catch(() => undefined);
      sentinel = null;
    };
  }, [active]);
}
