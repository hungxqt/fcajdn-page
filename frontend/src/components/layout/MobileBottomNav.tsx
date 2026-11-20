import { CalendarDays, Home, QrCode, UserRound } from 'lucide-react';
import type { ComponentType } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';

interface BottomNavItem {
  label: string;
  to: string;
  guestTo?: string;
  icon: ComponentType<{ className?: string; 'aria-hidden'?: boolean }>;
  active: (pathname: string) => boolean;
}

const items: BottomNavItem[] = [
  { label: 'Trang chủ', to: '/', icon: Home, active: (pathname) => pathname === '/' },
  { label: 'Sự kiện', to: '/events', icon: CalendarDays, active: (pathname) => pathname === '/events' },
  {
    label: 'Vé QR',
    to: '/me/participations',
    guestTo: '/login?next=%2Fme%2Fparticipations',
    icon: QrCode,
    active: (pathname) =>
      pathname.startsWith('/me/participations') || pathname === '/me/registrations',
  },
  {
    label: 'Cá nhân',
    to: '/me',
    guestTo: '/login?next=%2Fme',
    icon: UserRound,
    active: (pathname) => pathname === '/me' || pathname === '/settings/notifications',
  },
];

const visibleExactPaths = new Set([
  '/',
  '/events',
  '/me',
  '/me/participations',
  '/me/registrations',
  '/settings/notifications',
]);

function shouldShowMobileBottomNav(pathname: string) {
  return visibleExactPaths.has(pathname) || /^\/me\/submissions\/[^/]+$/.test(pathname);
}

export function MobileBottomNav() {
  const { user } = useAuth();
  const { pathname } = useLocation();

  if (!shouldShowMobileBottomNav(pathname)) return null;

  return (
    <nav
      aria-label="Điều hướng nhanh"
      data-bottom-nav-visible="true"
      className="glass fixed inset-x-0 bottom-0 z-40 h-(--layout-bottom-nav-height) border-0 border-t border-solid border-glass-border md:hidden"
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
