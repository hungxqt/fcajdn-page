import { CalendarDays, Home, QrCode, UserRound } from 'lucide-react';
import type { ComponentType } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { loginPath } from '@/lib/redirect';

interface BottomNavItem {
  label: string;
  to: string;
  guestTo?: string;
  icon: ComponentType<{ className?: string; 'aria-hidden'?: boolean }>;
  active: (pathname: string) => boolean;
}

const items: BottomNavItem[] = [
  { label: 'Home', to: '/', icon: Home, active: (pathname) => pathname === '/' },
  { label: 'Events', to: '/events', icon: CalendarDays, active: (pathname) => pathname === '/events' },
  {
    label: 'My events',
    to: '/me',
    guestTo: loginPath('/me'),
    icon: QrCode,
    active: (pathname) =>
      pathname === '/me' ||
      pathname.startsWith('/me/participations') ||
      pathname === '/me/registrations' ||
      pathname.startsWith('/me/submissions/') ||
      /^\/me\/events\/[^/]+$/.test(pathname),
  },
  {
    label: 'Profile',
    to: '/settings/notifications',
    guestTo: loginPath('/settings/notifications'),
    icon: UserRound,
    active: (pathname) => pathname === '/settings/notifications',
  },
];

const visibleExactPaths = new Set([
  '/',
  '/events',
  '/me',
  '/settings/notifications',
]);

function shouldShowMobileBottomNav(pathname: string) {
  return visibleExactPaths.has(pathname) || /^\/me\/(?:submissions|events)\/[^/]+$/.test(pathname);
}

export function MobileBottomNav() {
  const { user } = useAuth();
  const { pathname } = useLocation();

  if (!shouldShowMobileBottomNav(pathname)) return null;

  return (
    <nav
      aria-label="Quick navigation"
      data-bottom-nav-visible="true"
      className="mobile-bottom-nav-layout glass fixed inset-x-0 bottom-0 z-40 border-0 border-t border-solid border-glass-border md:hidden"
    >
      <div className="mx-auto grid h-full max-w-(--layout-container-max) grid-cols-4 px-1">
        {items.map((item) => {
          const Icon = item.icon;
          const active = item.active(pathname);
          const destination = !user && item.guestTo ? item.guestTo : item.to;
          return (
            <Link
              key={item.label}
              to={destination}
              aria-current={active ? 'page' : undefined}
              className="mx-1 my-1 flex min-w-0 flex-col items-center justify-center gap-0-5 rounded-md px-1 py-1 text-xs font-medium leading-none text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover active:text-text-strong motion-reduce:transition-none aria-[current=page]:font-semibold aria-[current=page]:text-text-strong"
            >
              <Icon aria-hidden={true} className="size-5 shrink-0" />
              <span className="max-w-full truncate">{item.label}</span>
            </Link>
          );
        })}
      </div>
    </nav>
  );
}
