import { Suspense } from 'react';
import { flushSync } from 'react-dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from '@testing-library/react';
import { lazyNamed, lazyNamedWithPreload } from './lazyRoute';

function Page() {
  return <p>Loaded page</p>;
}

describe('lazyNamedWithPreload', () => {
  let root: Root | null = null;
  let container: HTMLDivElement | null = null;

  afterEach(() => {
    act(() => root?.unmount());
    container?.remove();
    root = null;
    container = null;
  });

  function mount() {
    container = document.createElement('div');
    document.body.append(container);
    root = createRoot(container);
    act(() => {
      root?.render(<Suspense fallback={<p>Fallback</p>}>{null}</Suspense>);
    });
  }

  it('renders inside flushSync without the Suspense fallback once preloaded', async () => {
    const route = lazyNamedWithPreload(() => Promise.resolve({ Page }), 'Page');
    await route.preload();
    mount();

    act(() => {
      flushSync(() => {
        root?.render(
          <Suspense fallback={<p>Fallback</p>}>
            <route.Component />
          </Suspense>,
        );
      });
      // Checked inside the same act scope, right after the synchronous commit.
      expect(container).toHaveTextContent('Loaded page');
      expect(container).not.toHaveTextContent('Fallback');
    });
  });

  it('control: lazyNamed suspends in the same situation', async () => {
    const loader = () => Promise.resolve({ Page });
    const Lazy = lazyNamed(loader, 'Page');
    await loader();
    mount();
    act(() => {
      flushSync(() => {
        root?.render(
          <Suspense fallback={<p>Fallback</p>}>
            <Lazy />
          </Suspense>,
        );
      });
      expect(container).toHaveTextContent('Fallback');
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(container).toHaveTextContent('Loaded page');
  });

  it('imports the chunk once and retries after a failure', async () => {
    const loader = vi
      .fn<() => Promise<{ Page: typeof Page }>>()
      .mockRejectedValueOnce(new Error('chunk failed'))
      .mockResolvedValue({ Page });
    const route = lazyNamedWithPreload(loader, 'Page');
    await expect(route.preload()).rejects.toThrow('chunk failed');
    await expect(route.preload()).resolves.toBe(Page);
    await expect(route.preload()).resolves.toBe(Page);
    expect(loader).toHaveBeenCalledTimes(2);
  });
});
