import { Suspense, lazy, useEffect, useState } from 'react';
import { TOAST_EVENT, type ToastRequest } from './toast';

export type ToasterProps = {
  position?:
    | 'top-left'
    | 'top-right'
    | 'top-center'
    | 'bottom-left'
    | 'bottom-right'
    | 'bottom-center';
  duration?: number;
};

const loadToasterRenderer = () => import('./sonner-renderer');
const ToasterRenderer = lazy(loadToasterRenderer);

/**
 * Fetches the renderer once the page is idle, so a toast raised while the device is offline (the
 * check-in desk) still renders instead of failing to load its chunk and reloading the page.
 */
function usePrefetchToasterRenderer() {
  useEffect(() => {
    const prefetch = () => {
      void loadToasterRenderer().catch(() => undefined);
    };
    if (typeof window.requestIdleCallback === 'function') {
      const handle = window.requestIdleCallback(prefetch, { timeout: 5_000 });
      return () => window.cancelIdleCallback(handle);
    }
    const timer = window.setTimeout(prefetch, 2_000);
    return () => window.clearTimeout(timer);
  }, []);
}

function Toaster(props: ToasterProps) {
  const [requests, setRequests] = useState<ToastRequest[]>([]);
  usePrefetchToasterRenderer();

  useEffect(() => {
    const onToast = (event: Event) => {
      const request = (event as CustomEvent<ToastRequest>).detail;
      setRequests((current) => [...current, request]);
    };
    window.addEventListener(TOAST_EVENT, onToast);
    return () => window.removeEventListener(TOAST_EVENT, onToast);
  }, []);

  if (requests.length === 0) return null;

  return (
    <Suspense fallback={null}>
      <ToasterRenderer requests={requests} toasterProps={props} />
    </Suspense>
  );
}

export { Toaster };
