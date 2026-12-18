import { Suspense, useEffect, type ReactNode } from 'react';
import { Navigate, Outlet, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { RealtimeProvider } from '../../context/RealtimeContext';
import { clearChunkReloadMarker } from '../../lib/lazyRoute';
import { resolveAccountLocation } from '../../lib/redirect';
import { Toaster } from '../ui/shadcn/sonner';
import { TooltipProvider } from '../ui/shadcn/tooltip';
import { AppShell } from './AppShell';
import { RequireAuth } from './Guards';
import { NavigationScroll } from './NavigationScroll';
import { RouteErrorBoundary } from './RouteErrorBoundary';

function RouteFallback() {
  return (
    <div className="route-loading-fallback" role="status" aria-live="polite">
      <span className="route-loading-indicator" aria-hidden="true" />
      <span>Loading page…</span>
    </div>
  );
}

function ClearChunkReloadOnMount({ pathname }: { pathname: string }) {
  useEffect(() => {
    clearChunkReloadMarker(pathname);
  }, [pathname]);
  return null;
}

export function AccountRoute({ children }: { children: ReactNode }) {
  const { pathname, search, hash } = useLocation();
  const target = resolveAccountLocation(pathname, search, hash);
  if (target.pathname !== pathname || target.search !== search || target.hash !== hash) {
    return <Navigate replace to={target} />;
  }
  return <RequireAuth>{children}</RequireAuth>;
}

export function RouteGroup() {
  const location = useLocation();

  return (
    <RouteErrorBoundary resetKey={location.key}>
      <Suspense fallback={<RouteFallback />}>
        <ClearChunkReloadOnMount pathname={location.pathname} />
        <Outlet />
      </Suspense>
    </RouteErrorBoundary>
  );
}

export function AppDataRoot() {
  return (
    <TooltipProvider>
      <AuthProvider>
        <RealtimeProvider>
          <NavigationScroll>
            <AppShell>
              <Outlet />
            </AppShell>
          </NavigationScroll>
          <Toaster position="bottom-right" />
        </RealtimeProvider>
      </AuthProvider>
    </TooltipProvider>
  );
}
