import { Menu, QrCode } from 'lucide-react';
import { Link, useLocation } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { useCommunityFeatures } from '@/hooks/useCommunityFeatures';
import { cn } from '@/lib/utils';
import { authReturnPathFor, withNextParam } from '@/lib/redirect';
import { buttonVariants } from '@/components/ui/Button';
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/shadcn/sheet';
import { ThemeQuickToggle } from '@/components/theme/ThemeQuickToggle';
import { ThemeSelector } from '@/components/theme/ThemeSelector';
import { AccountMenuDropdown, AccountMenuSheetItems, mobileLinkClass } from './AccountMenu';
import { BrandLogo } from './BrandLogo';
import { NotificationBell } from './NotificationBell';

function currentFor(pathname: string, search: string, target: string) {
  if (target === '/events?tab=cfp') {
    return pathname === '/events' && new URLSearchParams(search).get('tab') === 'cfp';
  }
  if (target === '/events') {
    return (
      (pathname === '/events' || pathname.startsWith('/events/')) &&
      new URLSearchParams(search).get('tab') !== 'cfp'
    );
  }
  if (target === '/me') return pathname === '/me' || pathname.startsWith('/me/');
  return pathname === target;
}

export function TopNav() {
  const { user, isAdmin } = useAuth();
  const location = useLocation();
  const inAdminArea = isAdmin && (location.pathname === '/admin' || location.pathname.startsWith('/admin/'));
  // Guests come back to the page they were on after signing in or creating an account.
  const guestReturnPath = authReturnPathFor(location.pathname, location.search);
  const signInTo = withNextParam('/login', guestReturnPath);
  const registerTo = withNextParam('/register', guestReturnPath);

  const mainLinks = [
    { to: '/events', label: 'Events' },
    { to: '/series', label: 'Series' },
    { to: '/topic-bank', label: 'Topic bank' },
    { to: '/resources', label: 'Resources' },
    { to: '/impact', label: 'Impact' },
    { to: '/leaderboard', label: 'Leaderboard' },
  ];
  const { leaderboardEnabled } = useCommunityFeatures();
  const visibleLinks = mainLinks.filter((link) => link.to !== '/leaderboard' || leaderboardEnabled);

  return (
    <header className="glass sticky top-0 z-40 h-(--layout-header-height-mobile) border-0 border-b border-solid border-glass-border md:h-(--layout-header-height)">
      <div className="mx-auto ui-flex h-full w-full min-w-0 max-w-(--layout-container-max) ui-items-center ui-justify-between ui-gap-4 px-ext-16 md:ui-gap-6 md:px-7 lg:px-ext-32">
        <div className="ui-flex h-full min-w-0 ui-items-center ui-gap-6">
          <BrandLogo className="shell-brand-link min-h-control-lg md:max-w-none" />
          <nav aria-label="Primary" className="hidden h-full ui-items-center ui-gap-2 md:flex">
            {visibleLinks.slice(1).map(({ to, label }) => {
              const active = currentFor(location.pathname, location.search, to);
              return (
                <Link
                  key={to}
                  to={to}
                  data-slot="topnav-link"
                  aria-current={active ? 'page' : undefined}
                  className={cn(
                    'ui-inline-flex min-h-control-lg ui-items-center ui-justify-center rounded-lg px-3 ui-text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none',
                    active && 'bg-surface-muted font-semibold text-text-strong shadow-ring',
                    // The 768-1023px header has no room for a sixth link; the footer carries it there.
                    to === '/leaderboard' && 'max-lg:hidden!',
                  )}
                >
                  {label}
                </Link>
              );
            })}
          </nav>
        </div>

        <div className="hidden h-full shrink-0 ui-items-center ui-gap-2 md:flex">
          {user ? (
            <>
              <ThemeQuickToggle />
              <NotificationBell />
              <AccountMenuDropdown inAdminArea={inAdminArea} />
            </>
          ) : (
            <>
              <ThemeQuickToggle />
              <Link
                to={signInTo}
                data-slot="topnav-link"
                className="ui-inline-flex h-control-sm ui-items-center ui-justify-center rounded-md px-3 ui-text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
              >
                Sign in
              </Link>
              <Link to={registerTo} data-slot="button" className={buttonVariants({ variant: 'primary', size: 'sm' })}>
                Create account
              </Link>
            </>
          )}
        </div>

        <div className="ui-flex h-full shrink-0 ui-items-center ui-gap-1 md:hidden!">
          {inAdminArea ? (
            <Link
              to="/admin/check-in"
              data-slot="topnav-icon-link"
              aria-label="Scan QR code"
              className="ui-inline-flex h-control-lg w-control-lg ui-items-center ui-justify-center rounded-lg text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
            >
              <QrCode aria-hidden="true" className="size-6" />
            </Link>
          ) : null}
          <Sheet>
            <SheetTrigger asChild>
              <button
                type="button"
                data-slot="topnav-menu-trigger"
                className="ui-m-0 ui-inline-flex h-control-lg shrink-0 ui-items-center ui-justify-center gap-2 rounded-lg border-0 bg-transparent px-2 py-0 ui-text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
              >
                <Menu aria-hidden="true" className="size-5" />
                Site menu
              </button>
            </SheetTrigger>
            <SheetContent side="right" className="w-full max-w-full overflow-hidden">
              <SheetHeader className="shrink-0">
                <SheetTitle>Site menu</SheetTitle>
                <SheetDescription>Go to events, your events, and your account.</SheetDescription>
              </SheetHeader>
              <nav aria-label="Site navigation" className="flex min-h-0 flex-col gap-1 overflow-y-auto p-1 [&>*]:shrink-0">
                {visibleLinks.map((item) => (
                  <SheetClose asChild key={item.to}>
                    <Link
                      to={item.to}
                      className={mobileLinkClass}
                      aria-current={currentFor(location.pathname, location.search, item.to) ? 'page' : undefined}
                    >
                      {item.label}
                    </Link>
                  </SheetClose>
                ))}
                {user ? (
                  <AccountMenuSheetItems inAdminArea={inAdminArea} />
                ) : (
                  <div className="mt-4 flex flex-col gap-2 border-0 border-t border-solid border-border-hairline pt-4">
                    <ThemeSelector label="Theme" fullWidth />
                    <SheetClose asChild>
                      <Link to={signInTo} data-slot="button" className={cn(buttonVariants({ variant: 'secondary' }), 'w-full')}>
                        Sign in
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link to={registerTo} data-slot="button" className={cn(buttonVariants({ variant: 'primary' }), 'w-full')}>
                        Create account
                      </Link>
                    </SheetClose>
                  </div>
                )}
              </nav>
            </SheetContent>
          </Sheet>
        </div>
      </div>
    </header>
  );
}
