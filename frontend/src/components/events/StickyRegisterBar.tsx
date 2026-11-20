import type { ReactNode } from 'react';

interface StickyRegisterBarProps {
  status: string;
  children: ReactNode;
}

export function StickyRegisterBar({ status, children }: StickyRegisterBarProps) {
  return (
    <div
      className="glass fixed! inset-x-0 bottom-0 z-40 ui-flex! min-h-sticky-bar-height ui-items-center ui-justify-between ui-gap-3 border-t px-ext-16 py-2 md:hidden!"
      data-slot="sticky-register-bar"
      role="region"
      aria-label="Hành động tham gia"
    >
      <p className="ui-m-0 min-w-0 text-sm font-medium text-text-strong">{status}</p>
      <div className="shrink-0">{children}</div>
    </div>
  );
}
