import type { ReactNode } from 'react';
import { useLocation } from 'react-router-dom';
import { isAccountPath } from '@/lib/redirect';
import { useAuth } from '@/context/AuthContext';
import AdminLayout from './admin/AdminLayout';
import { MobileBottomNav } from './MobileBottomNav';
import { SiteFooter } from './SiteFooter';
import { SkipLink } from './SkipLink';
import { TopNav } from './TopNav';

export function AppShell({ children }: { children: ReactNode }) {
  const { pathname } = useLocation();
  const { isAdmin } = useAuth();
  const inAdminArea = isAdmin && pathname.startsWith('/admin');
  const hasMobileBottomNav =
    new Set([
      '/',
      '/events',
      '/me',
    ]).has(pathname) || isAccountPath(pathname) || /^\/me\/(?:submissions|events)\/[^/]+$/.test(pathname);

  return (
    <div className="flex min-h-screen min-w-0 flex-col overflow-x-clip bg-surface-base text-text-default">
      <SkipLink />
      <TopNav />
      <main
        id="main-content"
        tabIndex={-1}
        className={`mx-auto w-full min-w-0 max-w-(--layout-container-max) flex-1 px-ext-16 py-6 md:px-7 md:py-8 lg:px-ext-32 ${hasMobileBottomNav ? 'shell-main-with-bottom-nav' : ''}`}
      >
        {inAdminArea ? <AdminLayout>{children}</AdminLayout> : children}
      </main>
      <SiteFooter />
      <MobileBottomNav />
    </div>
  );
}
