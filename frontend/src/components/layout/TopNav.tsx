import { LogOut, Menu, QrCode, Shield, Ticket, UserRound } from 'lucide-react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { cn } from '@/lib/utils';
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

const desktopLinkClass =
  'inline-flex min-h-ext-32 items-center rounded-md px-4 py-2 text-sm font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover active:text-text-strong motion-reduce:transition-none aria-[current=page]:font-semibold aria-[current=page]:text-text-strong';

const mobileLinkClass =
  'inline-flex min-h-ext-48 w-full items-center gap-3 rounded-md px-4 py-3 text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none aria-[current=page]:font-semibold';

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
  const inAdminArea = isAdmin && location.pathname.startsWith('/admin');

  const handleLogout = () => {
    logout();
    navigate('/events');
  };

  const mainLinks = [
    { to: '/events', label: 'Sự kiện' },
    { to: '/events?tab=cfp', label: 'Nộp bài Speaker' },
  ];

  return (
    <header className="glass sticky top-0 z-40 h-(--layout-header-height-mobile) border-0 border-b border-solid border-glass-border md:h-(--layout-header-height)">
      <div className="mx-auto flex h-full min-w-0 max-w-(--layout-container-max) items-center justify-between gap-4 px-ext-16 md:gap-6 md:px-7 lg:px-ext-32">
        <div className="flex min-w-0 items-center gap-6">
          <BrandLogo className="shell-brand-link md:max-w-none" />
          <nav aria-label="Điều hướng chính" className="hidden items-center gap-1 md:flex">
            {mainLinks.map((item) => (
              <Link
                key={item.to}
                to={item.to}
                className={desktopLinkClass}
                aria-current={currentFor(location.pathname, location.search, item.to) ? 'page' : undefined}
              >
                {item.label}
              </Link>
            ))}
          </nav>
        </div>

        <div className="hidden shrink-0 items-center gap-2 md:flex">
          {user ? (
            <>
              <Link
                to="/me"
                className={desktopLinkClass}
                aria-current={location.pathname === '/me' ? 'page' : undefined}
              >
                <Ticket aria-hidden="true" className="size-ext-16" />
                Vé của tôi
              </Link>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label="Mở menu tài khoản"
                    className="m-0 inline-flex min-h-ext-48 min-w-ext-48 items-center justify-center rounded-lg border-0 bg-transparent p-2 outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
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
                    <Link to="/me">
                      <UserRound aria-hidden="true" className="size-ext-16" />
                      Cá nhân
                    </Link>
                  </DropdownMenuItem>
                  {isAdmin ? (
                    <DropdownMenuItem asChild>
                      <Link to="/admin/events">
                        <Shield aria-hidden="true" className="size-ext-16" />
                        Quản trị
                      </Link>
                    </DropdownMenuItem>
                  ) : null}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={handleLogout}>
                    <LogOut aria-hidden="true" className="size-ext-16" />
                    Đăng xuất
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </>
          ) : (
            <>
              <Link
                to="/login"
                className="inline-flex min-h-ext-32 items-center rounded-md px-4 py-2 text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
              >
                Đăng nhập
              </Link>
              <Link to="/register" data-slot="button" className={buttonVariants({ variant: 'primary', size: 'sm' })}>
                Tạo tài khoản
              </Link>
            </>
          )}
        </div>

        <div className="ui-flex shrink-0 items-center gap-1 md:hidden!">
          {inAdminArea ? (
            <Link
              to="/admin/check-in"
              aria-label="Quét QR"
              className="inline-flex min-h-ext-48 min-w-ext-48 items-center justify-center rounded-lg text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
            >
              <QrCode aria-hidden="true" className="size-6" />
            </Link>
          ) : null}
          <Sheet>
            <SheetTrigger asChild>
              <button
                type="button"
                aria-label="Mở menu điều hướng"
                className="m-0 inline-flex min-h-ext-48 min-w-ext-48 items-center justify-center rounded-lg border-0 bg-transparent p-0 text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
              >
                <Menu aria-hidden="true" className="size-6" />
              </button>
            </SheetTrigger>
            <SheetContent side="right" className="w-full max-w-full">
              <SheetHeader>
                <SheetTitle>Điều hướng</SheetTitle>
                <SheetDescription>Đi đến sự kiện, vé và tài khoản của bạn.</SheetDescription>
              </SheetHeader>
              <nav aria-label="Điều hướng di động" className="flex flex-col gap-1">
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
                        aria-current={location.pathname === '/me' ? 'page' : undefined}
                      >
                        <Ticket aria-hidden="true" className="size-5" />
                        Vé của tôi
                      </Link>
                    </SheetClose>
                    {isAdmin ? (
                      <SheetClose asChild>
                        <Link to="/admin/events" className={mobileLinkClass}>
                          <Shield aria-hidden="true" className="size-5" />
                          Quản trị
                        </Link>
                      </SheetClose>
                    ) : null}
                    <Button variant="secondary" className="mt-4 w-full" onClick={handleLogout}>
                      <LogOut aria-hidden="true" className="size-5" />
                      Đăng xuất
                    </Button>
                  </>
                ) : (
                  <div className="mt-4 flex flex-col gap-2 border-0 border-t border-solid border-border-hairline pt-4">
                    <SheetClose asChild>
                      <Link to="/login" data-slot="button" className={cn(buttonVariants({ variant: 'secondary' }), 'w-full')}>
                        Đăng nhập
                      </Link>
                    </SheetClose>
                    <SheetClose asChild>
                      <Link to="/register" data-slot="button" className={cn(buttonVariants({ variant: 'primary' }), 'w-full')}>
                        Tạo tài khoản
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
