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

const ToasterRenderer = lazy(() => import('./sonner-renderer'));

function Toaster(props: ToasterProps) {
  const [requests, setRequests] = useState<ToastRequest[]>([]);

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
