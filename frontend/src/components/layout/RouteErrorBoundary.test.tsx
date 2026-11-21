import { lazy, Suspense, type ReactNode } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  Link,
  MemoryRouter,
  Outlet,
  Route,
  Routes,
  useLocation,
} from 'react-router-dom';
import { RouteErrorBoundary } from './RouteErrorBoundary';

function BoundaryOutlet() {
  const location = useLocation();
  return (
    <RouteErrorBoundary resetKey={location.key}>
      <Outlet />
    </RouteErrorBoundary>
  );
}

function ThrowError({ children }: { children?: ReactNode }) {
  if (children) return children;
  throw new Error('Route render failed');
}

describe('RouteErrorBoundary', () => {
  beforeEach(() => {
    window.sessionStorage.clear();
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    window.sessionStorage.clear();
  });

  it('shows recovery actions when a lazy route import rejects', async () => {
    const reloadPage = vi.fn();
    const RejectedRoute = lazy(() => Promise.reject(new Error('Route module unavailable')));

    render(
      <MemoryRouter>
        <RouteErrorBoundary resetKey="route-1" reloadPage={reloadPage}>
          <Suspense fallback={<div>Loading</div>}>
            <RejectedRoute />
          </Suspense>
        </RouteErrorBoundary>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not load the page. Check your connection and try again.',
    );
    await userEvent.click(screen.getByRole('button', { name: 'Reload page' }));
    expect(reloadPage).toHaveBeenCalledOnce();
    expect(screen.getByRole('link', { name: 'Back to home' })).toHaveAttribute('href', '/');
  });

  it('auto-reloads a chunk failure only once per session', async () => {
    const reloadPage = vi.fn();
    const RejectedChunk = lazy(() =>
      Promise.reject(new TypeError('Failed to fetch dynamically imported module')),
    );

    render(
      <MemoryRouter>
        <RouteErrorBoundary resetKey="route-1" reloadPage={reloadPage}>
          <Suspense fallback={<div>Loading</div>}>
            <RejectedChunk />
          </Suspense>
        </RouteErrorBoundary>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(reloadPage).toHaveBeenCalledOnce();
    expect(window.sessionStorage.getItem('fcaj:route-chunk-auto-reloaded')).toBe('true');
  });

  it('resets the error state after navigation', async () => {
    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/broken']}>
        <nav>
          <Link to="/healthy">Go to another page</Link>
        </nav>
        <Routes>
          <Route element={<BoundaryOutlet />}>
            <Route path="/broken" element={<ThrowError />} />
            <Route path="/healthy" element={<h1>Page loaded</h1>} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );

    expect(screen.getByRole('alert')).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'Go to another page' }));
    expect(await screen.findByRole('heading', { name: 'Page loaded' })).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
