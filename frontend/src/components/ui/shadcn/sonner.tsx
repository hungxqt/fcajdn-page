import { CheckCircle, CircleAlert, Info, LoaderCircle, XCircle } from 'lucide-react';
import { Toaster as Sonner, type ToasterProps } from 'sonner';

function Toaster(props: ToasterProps) {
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
          actionButton: 'rounded-lg bg-action-primary px-4 py-2 font-inherit text-text-inverse focus-visible:outline-none focus-visible:shadow-focus',
          cancelButton: 'rounded-lg bg-action-secondary px-4 py-2 font-inherit text-text-default focus-visible:outline-none focus-visible:shadow-focus',
          error: 'border-status-error-ring bg-status-error-surface text-status-error-text',
        },
      }}
      {...props}
    />
  );
}
export { Toaster };
