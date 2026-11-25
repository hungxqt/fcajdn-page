import type { ReactNode } from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2, Info } from 'lucide-react';
import { cn } from '@/lib/utils';

export type AlertTone = 'info' | 'success' | 'warning' | 'destructive';

export function Alert({
  tone = 'info',
  title,
  children,
  action,
  className,
}: {
  tone?: AlertTone;
  title?: string;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  const Icon =
    tone === 'destructive'
      ? AlertCircle
      : tone === 'success'
        ? CheckCircle2
        : tone === 'warning'
          ? AlertTriangle
          : Info;

  return (
    <div
      className={cn(
        'ui-flex box-border flex-wrap ui-items-start gap-3 rounded-md border border-solid p-4 font-sans ui-text-sm leading-body-sm',
        tone === 'destructive'
          ? 'border-status-error-ring bg-status-error-surface text-status-error-text'
          : 'border-border-hairline bg-surface-muted text-text-muted',
        className,
      )}
      role={tone === 'destructive' ? 'alert' : 'status'}
      data-slot="alert"
      data-tone={tone}
    >
      <Icon className="mt-1 size-ext-16 shrink-0" aria-hidden="true" />
      <div className="min-w-0 flex-1 wrap-anywhere">
        {title ? <div className="font-semibold text-inherit">{title}</div> : null}
        {children ? <div className={title ? 'mt-1' : undefined}>{children}</div> : null}
      </div>
      {action ? <div className="max-w-full shrink-0">{action}</div> : null}
    </div>
  );
}
