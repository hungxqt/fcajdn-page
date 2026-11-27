import type { ReactNode } from 'react';

export function AccountFrame({ children, navigation }: { children: ReactNode; navigation?: ReactNode }) {
  return (
    <div
      className="mx-auto box-border ui-flex-col [gap:var(--spacing-7)] w-full max-w-(--layout-container-max)"
      data-slot="account-frame"
    >
      {navigation ? (
        <div className="grid min-w-0 grid-cols-1 ui-gap-6 md:grid-cols-12">
          <div className="min-w-0 md:col-span-3">{navigation}</div>
          <div className="min-w-0 md:col-span-9">{children}</div>
        </div>
      ) : children}
    </div>
  );
}
