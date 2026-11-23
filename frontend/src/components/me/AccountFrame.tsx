import type { ReactNode } from 'react';

/**
 * Wrapper for the signed-in member pages (My events, the event view, proposals, tickets, profile).
 * There is no side navigation: the top bar, the avatar menu and the phone bottom bar already link to
 * My events and Profile, and a one-item sidebar only took width from the content.
 */
export function AccountFrame({ children }: { children: ReactNode }) {
  return (
    <div
      className="mx-auto box-border ui-flex-col [gap:var(--spacing-7)] w-full max-w-(--layout-container-max)"
      data-slot="account-frame"
    >
      {children}
    </div>
  );
}
