import { ACCOUNT_PATHS, isAccountPath } from '@/lib/redirect';
import { Award, LogOut, Menu, QrCode, Shield, Ticket, UserRound } from 'lucide-react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { cn } from '@/lib/utils';
import { authReturnPathFor, withNextParam } from '@/lib/redirect';
import { Button, buttonVariants } from '@/components/ui/Button';
import { UserAvatar } from '@/components/ui/UserAvatar';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/shadcn/dropdown-menu';
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/shadcn/sheet';
import { BrandLogo } from './BrandLogo';
import { NotificationBell } from './NotificationBell';

const mobileLinkClass =
  'ui-inline-flex min-h-ext-48 w-full ui-items-center ui-gap-3 rounded-md px-4 py-3 ui-text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none aria-[current=page]:bg-surface-muted aria-[current=page]:font-semibold aria-[current=page]:text-text-strong';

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
  const { user, isAdmin, logout } = useAuth();
  const location = useLocation();
  const navigate = useNavigate();
  const inAdminArea = isAdmin && (location.pathname === '/admin' || location.pathname.startsWith('/admin/'));
  const seriesPath = inAdminArea ? '/admin/series' : '/series';
  const topicBankPath = inAdminArea ? '/admin/topic-bank' : '/topic-bank';
  const resourcesPath = inAdminArea ? '/admin/resources' : '/resources';
  const impactPath = inAdminArea ? '/admin/analytics' : '/impact';
  // Guests come back to the page they were on after signing in or creating an account.
  const guestReturnPath = authReturnPathFor(location.pathname, location.search);
  const signInTo = withNextParam('/login', guestReturnPath);
  const registerTo = withNextParam('/register', guestReturnPath);

  const handleLogout = () => {
    void logout().finally(() => {
      navigate('/events');
    });
  };

  const mainLinks = [
    { to: '/events', label: 'Events' },
    { to: seriesPath, label: 'Series' },
    { to: topicBankPath, label: 'Topic bank' },
    { to: resourcesPath, label: 'Resources' },
    { to: impactPath, label: 'Impact' },
  ];

  const seriesActive = currentFor(location.pathname, location.search, seriesPath);
  const topicBankActive = currentFor(location.pathname, location.search, topicBankPath);
  const resourcesActive = currentFor(location.pathname, location.search, resourcesPath);
  const impactActive = currentFor(location.pathname, location.search, impactPath);

  return (
    <header className="glass sticky top-0 z-40 h-(--layout-header-height-mobile) border-0 border-b border-solid border-glass-border md:h-(--layout-header-height)">
      <div className="mx-auto ui-flex h-full w-full min-w-0 max-w-(--layout-container-max) ui-items-center ui-justify-between ui-gap-4 px-ext-16 md:ui-gap-6 md:px-7 lg:px-ext-32">
        <div className="ui-flex h-full min-w-0 ui-items-center ui-gap-6">
          <BrandLogo className="shell-brand-link min-h-control-lg md:max-w-none" />
          <nav aria-label="Primary" className="hidden h-full ui-items-center ui-gap-2 md:flex">
            <Link
              to={seriesPath}
              data-slot="topnav-link"
              aria-current={seriesActive ? 'page' : undefined}
              className={cn(
                'ui-inline-flex min-h-control-lg ui-items-center ui-justify-center rounded-lg px-3 ui-text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none',
                seriesActive && 'bg-surface-muted font-semibold text-text-strong shadow-ring',
              )}
            >
              Series
            </Link>
            <Link
              to={topicBankPath}
              data-slot="topnav-link"
              aria-current={topicBankActive ? 'page' : undefined}
              className={cn(
                'ui-inline-flex min-h-control-lg ui-items-center ui-justify-center rounded-lg px-3 ui-text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none',
                topicBankActive && 'bg-surface-muted font-semibold text-text-strong shadow-ring',
              )}
            >
              Topic bank
            </Link>
            <Link
              to={resourcesPath}
              data-slot="topnav-link"
              aria-current={resourcesActive ? 'page' : undefined}
              className={cn(
                'ui-inline-flex min-h-control-lg ui-items-center ui-justify-center rounded-lg px-3 ui-text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none',
                resourcesActive && 'bg-surface-muted font-semibold text-text-strong shadow-ring',
              )}
            >
              Resources
            </Link>
            <Link
              to={impactPath}
              data-slot="topnav-link"
              aria-current={impactActive ? 'page' : undefined}
              className={cn(
                'ui-inline-flex min-h-control-lg ui-items-center ui-justify-center rounded-lg px-3 ui-text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none',
                impactActive && 'bg-surface-muted font-semibold text-text-strong shadow-ring',
              )}
            >
              Impact
            </Link>
          </nav>
        </div>

        <div className="hidden h-full shrink-0 ui-items-center ui-gap-2 md:flex">
          {user ? (
            <>
              <NotificationBell />
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    data-slot="account-menu-trigger"
                    aria-label="Open account menu"
                    className="ui-m-0 ui-inline-flex h-control-lg w-control-lg ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
                  >
                    <UserAvatar
                      avatar={user.avatar ?? null}
                      name={user.name}
                      userId={user.id}
                      size={32}
                      decorative
                    />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-(--layout-sidebar-width)">
                  <DropdownMenuLabel className="normal-case tracking-normal">
                    <span className="block truncate text-text-strong">{user.name}</span>
                    <span className="block truncate font-normal text-text-muted">{user.email}</span>
                  </DropdownMenuLabel>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem asChild>
                    <Link to={ACCOUNT_PATHS.profile}>
                      <UserRound aria-hidden="true" className="size-ext-16" />
                      Profile
                    </Link>
                  </DropdownMenuItem>
                  <DropdownMenuItem asChild>
                    <Link to="/me">
                      <Ticket aria-hidden="true" className="size-ext-16" />
                      My events
                    </Link>
                  </DropdownMenuItem>
                  <DropdownMenuItem asChild>
                    <Link to="/me/engagement">
                      <Award aria-hidden="true" className="size-ext-16" />
                      Badges &amp; feeds
                    </Link>
                  </DropdownMenuItem>
                  <DropdownMenuItem asChild>
                    <Link to="/me/staff-events">
                      <QrCode aria-hidden="true" className="size-ext-16" />
                      Staff events
                    </Link>
                  </DropdownMenuItem>
                  {isAdmin ? (
                    <DropdownMenuItem asChild>
                      <Link to="/admin/events">
                        <Shield aria-hidden="true" className="size-ext-16" />
                        Admin
                      </Link>
                    </DropdownMenuItem>
                  ) : null}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={handleLogout}>
                    <LogOut aria-hidden="true" className="size-ext-16" />
                    Sign out
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </>
          ) : (
            <>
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
                aria-label="Open navigation menu"
                className="ui-m-0 ui-inline-flex h-control-lg w-control-lg ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
              >
                <Menu aria-hidden="true" className="size-6" />
              </button>
            </SheetTrigger>
            <SheetContent side="right" className="w-full max-w-full">
              <SheetHeader>
                <SheetTitle>Navigation</SheetTitle>
                <SheetDescription>Go to events, your events, and your account.</SheetDescription>
              </SheetHeader>
              <nav aria-label="Mobile navigation" className="flex flex-col gap-1">
                {mainLinks.map((item) => (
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
                  <>
                    <SheetClose asChild>
                      <Link
                        to="/me"
                        className={mobileLinkClass}
                        aria-current={location.pathname === '/me' || location.pathname.startsWith('/me/events/') ? 'page' : undefined}
                      >
                        My events
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link
                        to="/me/engagement"
                        className={mobileLinkClass}
                        aria-current={location.pathname === '/me/engagement' ? 'page' : undefined}
                      >
                        Badges &amp; feeds
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link
                        to="/me/staff-events"
                        className={mobileLinkClass}
                        aria-current={location.pathname === '/me/staff-events' ? 'page' : undefined}
                      >
                        Staff events
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link
                        to="/me/notifications"
                        className={mobileLinkClass}
                        aria-current={location.pathname === '/me/notifications' ? 'page' : undefined}
                      >
                        Notifications
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link
                        to={ACCOUNT_PATHS.profile}
                        className={mobileLinkClass}
                        aria-current={isAccountPath(location.pathname) ? 'page' : undefined}
                      >
                        Profile
                      </Link>
                    </SheetClose>
                    {isAdmin ? (
                      <SheetClose asChild>
                        <Link to="/admin/events" className={mobileLinkClass}>
                          Admin
                        </Link>
                      </SheetClose>
                    ) : null}
                    <Button variant="secondary" className="mt-4 w-full" onClick={handleLogout}>
                      <LogOut aria-hidden="true" className="size-5" />
                      Sign out
                    </Button>
                  </>
                ) : (
                  <div className="mt-4 flex flex-col gap-2 border-0 border-t border-solid border-border-hairline pt-4">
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
