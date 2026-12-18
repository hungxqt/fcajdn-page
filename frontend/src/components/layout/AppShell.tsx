import { useEffect, useState, type ReactNode } from 'react';
import { Navigate, useLocation } from 'react-router-dom';
import { captureAttributionFromUrl } from '@/lib/attribution';
import { isAccountPath } from '@/lib/redirect';
import { useAuth } from '@/context/AuthContext';
import AdminLayout from './admin/AdminLayout';
import { BottomActionsSlotContext } from './BottomActionsSlotContext';
import { MobileBottomNav } from './MobileBottomNav';
import { SiteFooter } from './SiteFooter';
import { SkipLink } from './SkipLink';
import { TopNav } from './TopNav';

export function AppShell({ children }: { children: ReactNode }) {
  const { pathname, search } = useLocation();
  const { isAdmin, kioskLockedEventId } = useAuth();
  const [bottomActionsSlot, setBottomActionsSlot] = useState<HTMLDivElement | null>(null);
  useEffect(() => {
    captureAttributionFromUrl(pathname, search);
  }, [pathname, search]);
  const isLuckyDrawPresentRoute = /^\/admin\/events\/[^/]+\/lucky-draw\/present$/.test(pathname);
  const isLivePollsPresentRoute = /^\/admin\/events\/[^/]+\/live-polls\/present$/.test(pathname);
  const isKioskRoute = pathname === '/admin/check-in/kiosk';

  if (kioskLockedEventId && !isKioskRoute) {
    return (
      <Navigate
        to={`/admin/check-in/kiosk?event=${encodeURIComponent(kioskLockedEventId)}`}
        replace
      />
    );
  }
  const inAdminArea = isAdmin && pathname.startsWith('/admin');
  const hasMobileBottomNav =
    new Set([
      '/',
      '/events',
      '/me',
    ]).has(pathname) || isAccountPath(pathname) || /^\/me\/(?:submissions|events)\/[^/]+$/.test(pathname);

  if (isLuckyDrawPresentRoute || isLivePollsPresentRoute || isKioskRoute) {
    return (
      <div className="theme-stage min-h-screen min-w-0 bg-surface-inverse text-text-inverse">
        <SkipLink />
        <main id="main-content" tabIndex={-1} className="min-h-screen w-full min-w-0">
          {children}
        </main>
      </div>
    );
  }

  return (
    <div className="flex min-h-screen min-w-0 flex-col overflow-x-clip bg-surface-base text-text-default">
      <SkipLink />
      <TopNav />
      <main
        id="main-content"
        tabIndex={-1}
        className={`mx-auto w-full min-w-0 max-w-(--layout-container-max) flex-1 px-ext-16 py-6 md:px-7 md:py-8 lg:px-ext-32 ${hasMobileBottomNav ? 'shell-main-with-bottom-nav' : ''}`}
      >
        <BottomActionsSlotContext.Provider value={bottomActionsSlot}>
          {inAdminArea ? <AdminLayout>{children}</AdminLayout> : children}
        </BottomActionsSlotContext.Provider>
      </main>
      <SiteFooter />
      {/* Keep the sticky bar's space after the footer, including while the inline action is visible. */}
      <div ref={setBottomActionsSlot} className="contents" />
      <MobileBottomNav />
    </div>
  );
}
