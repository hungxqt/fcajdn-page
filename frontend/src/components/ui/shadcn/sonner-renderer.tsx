import { useEffect, useRef } from 'react';
import { CheckCircle, CircleAlert, Info, LoaderCircle, XCircle } from 'lucide-react';
import { Toaster as Sonner, toast as sonnerToast, type ToasterProps } from 'sonner';
import type { ToastRequest } from './toast';

function showToast(request: ToastRequest) {
  const options = { id: request.id, ...request.options };
  switch (request.kind) {
    case 'success':
      sonnerToast.success(request.message, options);
      break;
    case 'info':
      sonnerToast.info(request.message, options);
      break;
    case 'warning':
      sonnerToast.warning(request.message, options);
      break;
    case 'error':
      sonnerToast.error(request.message, options);
      break;
    case 'loading':
      sonnerToast.loading(request.message, options);
      break;
    default:
      sonnerToast(request.message, options);
  }
}

export default function ToasterRenderer({
  requests,
  toasterProps,
}: {
  requests: ToastRequest[];
  toasterProps: ToasterProps;
}) {
  const delivered = useRef(new Set<number>());

  useEffect(() => {
    for (const request of requests) {
      if (delivered.current.has(request.id)) continue;
      delivered.current.add(request.id);
      showToast(request);
    }
  }, [requests]);

  return (
    <Sonner
      theme="light"
      icons={{
        success: <CheckCircle aria-hidden="true" className="size-4" />,
        info: <Info aria-hidden="true" className="size-4" />,
        warning: <CircleAlert aria-hidden="true" className="size-4" />,
        error: <XCircle aria-hidden="true" className="size-4" />,
        loading: <LoaderCircle aria-hidden="true" className="size-4 animate-spin motion-reduce:animate-none" />,
      }}
      toastOptions={{
        classNames: {
          toast: 'box-border rounded-md border border-solid border-border-default bg-surface-base font-sans ui-text-sm text-text-default shadow-overlay',
          title: 'ui-font-semibold text-text-strong',
          description: 'text-text-muted',
          actionButton: 'rounded-lg bg-action-primary px-4 py-2 font-inherit text-text-inverse focus-visible:outline-hidden focus-visible:shadow-focus',
          cancelButton: 'rounded-lg bg-action-secondary px-4 py-2 font-inherit text-text-default focus-visible:outline-hidden focus-visible:shadow-focus',
          error: 'border-status-error-ring bg-status-error-surface text-status-error-text',
        },
      }}
      {...toasterProps}
    />
  );
}
