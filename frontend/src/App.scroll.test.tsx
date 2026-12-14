import { act, cleanup, render, screen } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { appRoutes } from './routes';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it('resets for a new pathname and restores coordinates for back and forward', async () => {
  let position = { x: 0, y: 0 };
  let scrollHeight = window.innerHeight + 900;
  let onResize: () => void = () => {};
  const disconnect = vi.fn();
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { onResize = callback; }
    observe() {}
    disconnect = disconnect;
  });
  vi.spyOn(document.documentElement, 'scrollHeight', 'get').mockImplementation(() => scrollHeight);
  vi.spyOn(window, 'scrollX', 'get').mockImplementation(() => position.x);
  vi.spyOn(window, 'scrollY', 'get').mockImplementation(() => position.y);
  const scroll = vi.spyOn(window, 'scrollTo').mockImplementation((left?: number | ScrollToOptions, top?: number) => {
    position = typeof left === 'object'
      ? { x: left.left ?? 0, y: Math.min(left.top ?? 0, scrollHeight - window.innerHeight) }
      : { x: left ?? 0, y: top ?? 0 };
  });
  const anchorScroll = vi.fn();
  const router = createMemoryRouter([{
    ...appRoutes[0],
    index: false,
    children: [
      { path: '/admin/users', element: <h1>Users</h1> },
      { path: '/admin/users/one', element: <h1>Profile</h1> },
      {
        path: '/me/profile/security',
        element: <h1 id="security-methods" ref={(node) => { if (node) node.scrollIntoView = anchorScroll; }}>Security methods</h1>,
      },
    ],
  }], { initialEntries: ['/admin/users'] });
  render(<RouterProvider router={router} />);
  const go = async (to: string | number) => {
    await act(async () => {
      if (typeof to === 'string') await router.navigate(to);
      else await router.navigate(to);
    });
  };
  scroll.mockClear();

  position = { x: 5, y: 850 };
  await go('/admin/users?page=2');
  await go('/admin/users?page=2#missing');
  expect(scroll).not.toHaveBeenCalled();

  await go('/admin/users/one');
  expect(screen.getByRole('heading', { name: 'Profile' })).toBeInTheDocument();
  expect(position).toEqual({ x: 0, y: 0 });
  position = { x: 0, y: 225 };
  scrollHeight = window.innerHeight + 100;
  await go(-1);
  expect(position).toEqual({ x: 5, y: 100 });
  scrollHeight = window.innerHeight + 900;
  onResize();
  expect(position).toEqual({ x: 5, y: 850 });
  expect(disconnect).toHaveBeenCalledOnce();
  await go(1);
  expect(position).toEqual({ x: 0, y: 225 });

  scroll.mockClear();
  await go('/me/profile/security#security-methods');
  expect(anchorScroll).toHaveBeenCalledWith({ block: 'start' });
  expect(scroll).not.toHaveBeenCalled();
  await go('/me/profile/security');
  expect(scroll).not.toHaveBeenCalled();
  await go('/me/profile/security#security-methods');
  expect(anchorScroll).toHaveBeenCalledTimes(2);
});
