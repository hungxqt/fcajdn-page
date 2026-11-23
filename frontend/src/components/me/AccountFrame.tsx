import type { ReactNode } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { cn } from '@/lib/utils';

const links = [
  {
    label: 'My events',
    to: '/me',
    active: (path: string) =>
      path === '/me' ||
      path.startsWith('/me/events/') ||
      path.startsWith('/me/submissions/') ||
      path.startsWith('/me/participations') ||
      path === '/me/registrations',
  },
  {
    label: 'Profile',
    to: '/settings/notifications',
    active: (path: string) => path === '/settings/notifications',
  },
];

/** Account pages: sticky vertical navigation on the left from md up, horizontal tabs on mobile. */
export function AccountFrame({ children, showNavigation = true }: { children: ReactNode; showNavigation?: boolean }) {
  const { pathname } = useLocation();

  if (!showNavigation) {
    return <div className="mx-auto box-border ui-flex-col [gap:var(--spacing-7)] w-full max-w-(--layout-container-max)">{children}</div>;
  }

  return (
    <div className="account-frame grid grid-cols-1 ui-gap-6 w-full min-w-0 md:grid-cols-12" data-slot="account-frame">
      <nav aria-label="Account" className="account-nav min-w-0 md:col-span-3">
        <div className="account-nav-list">
          {links.map((link) => {
            const current = link.active(pathname);
            return (
              <Link
                key={link.to}
                to={link.to}
                aria-current={current ? 'page' : undefined}
                data-slot="account-nav-link"
                className={cn('account-nav-link', current ? 'account-nav-link-current' : '')}
              >
                {link.label}
              </Link>
            );
          })}
        </div>
      </nav>
      <div className="ui-flex ui-flex-col [gap:var(--spacing-7)] min-w-0 md:col-span-9">{children}</div>
    </div>
  );
}
