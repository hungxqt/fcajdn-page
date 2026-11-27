import type { ReactNode } from 'react';

interface StickyRegisterBarProps {
  status: string;
  description?: string;
  children?: ReactNode;
}

export function StickyRegisterBar({ status, description, children }: StickyRegisterBarProps) {
  return (
    <div
      className="sticky-register-bar-layout glass fixed inset-x-0 bottom-0 z-40 items-center justify-between gap-3 border-t px-ext-16 py-4"
      data-slot="sticky-register-bar"
      role="region"
      aria-label="Participation actions"
    >
      <div className="min-w-0">
        <p className="ui-m-0 text-sm font-medium leading-tight text-text-strong">{status}</p>
        {description ? <p className="ui-m-0 text-xs leading-tight text-text-muted">{description}</p> : null}
      </div>
      {children ? <div className="shrink-0">{children}</div> : null}
    </div>
  );
}
