import type { ReactNode } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { cn } from '@/lib/utils';

const links = [
  { label: 'Vé của tôi', to: '/me', active: (path: string) => path === '/me' },
  {
    label: 'Đăng ký & Bài nộp',
    to: '/me/participations',
    active: (path: string, search: string) =>
      (path === '/me/participations' || path === '/me/registrations') &&
      new URLSearchParams(search).get('tab') !== 'history',
  },
  {
    label: 'Lịch sử',
    to: '/me/participations?tab=history',
    active: (path: string, search: string) =>
      (path === '/me/participations' || path === '/me/registrations') &&
      new URLSearchParams(search).get('tab') === 'history',
  },
  {
    label: 'Hồ sơ',
    to: '/settings/notifications',
    active: (path: string) => path === '/settings/notifications',
  },
];

export function AccountFrame({ children, showNavigation = true }: { children: ReactNode; showNavigation?: boolean }) {
  const { pathname, search } = useLocation();

  return (
    <div className="mx-auto box-border ui-flex-col [gap:var(--spacing-7)] w-full max-w-[var(--layout-reading-max)] px-ext-16 md:px-7 lg:px-ext-32">
      {showNavigation ? (
        <nav aria-label="Tài khoản" className="overflow-x-auto border-0 border-b border-solid border-border-hairline">
          <div className="ui-flex min-w-max ui-items-center ui-gap-1">
            {links.map((link) => {
              const current = link.active(pathname, search);
              return (
                <Link
                  key={link.to}
                  to={link.to}
                  aria-current={current ? 'page' : undefined}
                  className={cn(
                    'box-border ui-flex min-h-11 ui-items-center whitespace-nowrap border-0 border-b-2 border-solid px-3 py-3 text-sm font-medium text-text-muted no-underline outline-none focus-visible:shadow-focus',
                    current
                      ? 'border-border-focus text-text-strong'
                      : 'border-transparent hover:bg-surface-muted hover:text-text-strong',
                  )}
                >
                  {link.label}
                </Link>
              );
            })}
          </div>
        </nav>
      ) : null}
      {children}
    </div>
  );
}
