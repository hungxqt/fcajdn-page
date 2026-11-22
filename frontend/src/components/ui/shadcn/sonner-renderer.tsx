import { useEffect, useState } from 'react';
import { CheckCircle, CircleAlert, Info, LoaderCircle, X, XCircle } from 'lucide-react';
import { cn } from '@/lib/utils';
import type { ToasterProps } from './sonner';
import type { ToastKind, ToastRequest } from './toast';

const POSITION_CLASSES: Record<NonNullable<ToasterProps['position']>, string> = {
  'top-left': 'left-4 top-4 items-start',
  'top-right': 'right-4 top-4 items-end',
  'top-center': 'left-1/2 top-4 -translate-x-1/2 items-center',
  'bottom-left': 'bottom-4 left-4 items-start',
  'bottom-right': 'bottom-4 right-4 items-end',
  'bottom-center': 'bottom-4 left-1/2 -translate-x-1/2 items-center',
};

function renderKindIcon(kind: ToastKind) {
  switch (kind) {
    case 'success':
      return <CheckCircle aria-hidden="true" className="size-4 shrink-0 text-status-success-text" />;
    case 'info':
      return <Info aria-hidden="true" className="size-4 shrink-0 text-status-info-text" />;
    case 'warning':
      return <CircleAlert aria-hidden="true" className="size-4 shrink-0 text-status-warning-text" />;
    case 'error':
      return <XCircle aria-hidden="true" className="size-4 shrink-0 text-status-error-text" />;
    case 'loading':
      return <LoaderCircle aria-hidden="true" className="size-4 shrink-0 animate-spin motion-reduce:animate-none" />;
    default:
      return null;
  }
}

export default function ToasterRenderer({
  requests,
  toasterProps,
}: {
  requests: ToastRequest[];
  toasterProps: ToasterProps;
}) {
  const [dismissedIds, setDismissedIds] = useState<Set<number>>(() => new Set());
  const defaultDuration = toasterProps.duration ?? 4000;
  const position = toasterProps.position ?? 'bottom-right';

  const visibleRequests = requests.filter((request) => !dismissedIds.has(request.id));

  useEffect(() => {
    const timers: number[] = [];
    for (const request of visibleRequests) {
      if (request.kind === 'loading') continue;
      const delay = request.options?.duration ?? defaultDuration;
      if (delay <= 0 || !Number.isFinite(delay)) continue;
      const timer = window.setTimeout(() => {
        setDismissedIds((prev) => {
          if (prev.has(request.id)) return prev;
          const next = new Set(prev);
          next.add(request.id);
          return next;
        });
      }, delay);
      timers.push(timer);
    }
    return () => {
      for (const timer of timers) {
        window.clearTimeout(timer);
      }
    };
  }, [visibleRequests, defaultDuration]);

  if (visibleRequests.length === 0) return null;

  return (
    <section
      aria-label="Notifications"
      aria-live="polite"
      className={cn(
        'pointer-events-none fixed z-50 ui-flex max-w-sm ui-flex-col ui-gap-2',
        POSITION_CLASSES[position],
      )}
    >
      {visibleRequests.map((request) => {
        const isError = request.kind === 'error';
        return (
          <div
            key={request.id}
            role={isError ? 'alert' : 'status'}
            className={cn(
              'pointer-events-auto box-border ui-flex w-full ui-items-start ui-gap-3 rounded-md border border-solid p-4 font-sans ui-text-sm shadow-overlay',
              isError
                ? 'border-status-error-ring bg-status-error-surface text-status-error-text'
                : 'border-border-default bg-surface-base text-text-default',
            )}
          >
            {renderKindIcon(request.kind)}
            <div className="min-w-0 flex-1">
              <div className="ui-font-semibold text-text-strong">{request.message}</div>
              {request.options?.description ? (
                <div className="mt-1 text-text-muted">{request.options.description}</div>
              ) : null}
              {request.options?.action || request.options?.cancel ? (
                <div className="mt-2 ui-flex ui-flex-wrap ui-gap-2">
                  {request.options.action ? (
                    <button
                      type="button"
                      className="rounded-lg border-0 bg-action-primary px-3 py-1 font-inherit ui-text-xs text-text-inverse focus-visible:outline-hidden focus-visible:shadow-focus"
                      onClick={request.options.action.onClick}
                    >
                      {request.options.action.label}
                    </button>
                  ) : null}
                  {request.options.cancel ? (
                    <button
                      type="button"
                      className="rounded-lg border-0 bg-action-secondary px-3 py-1 font-inherit ui-text-xs text-text-default focus-visible:outline-hidden focus-visible:shadow-focus"
                      onClick={() => {
                        request.options?.cancel?.onClick?.();
                        setDismissedIds((prev) => new Set(prev).add(request.id));
                      }}
                    >
                      {request.options.cancel.label}
                    </button>
                  ) : null}
                </div>
              ) : null}
            </div>
            <button
              type="button"
              aria-label="Close notification"
              className="ui-m-0 inline-flex h-6 w-6 shrink-0 ui-items-center justify-center rounded-md border-0 bg-transparent p-0 text-text-muted hover:bg-surface-muted hover:text-text-strong focus-visible:outline-hidden focus-visible:shadow-focus"
              onClick={() => setDismissedIds((prev) => new Set(prev).add(request.id))}
            >
              <X aria-hidden="true" className="size-4" />
            </button>
          </div>
        );
      })}
    </section>
  );
}
