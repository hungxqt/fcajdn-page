import { lazy, type ComponentType, type LazyExoticComponent } from 'react';

export const CHUNK_RELOAD_PREFIX = 'fcaj:chunk_reload:';

const CHUNK_ERROR_PATTERNS = [
  'failed to fetch dynamically imported module',
  'importing a module script failed',
  'error loading dynamically imported module',
  'not a valid javascript mime type',
  'unable to preload css',
  'loading chunk',
  'chunkloaderror',
];

export function isChunkLoadError(err: unknown): boolean {
  if (!err) return false;
  const name =
    typeof err === 'object' && 'name' in err && typeof (err as { name?: unknown }).name === 'string'
      ? (err as { name: string }).name.toLowerCase()
      : '';
  const message =
    err instanceof Error
      ? err.message.toLowerCase()
      : typeof err === 'string'
        ? err.toLowerCase()
        : typeof err === 'object' &&
            'message' in err &&
            typeof (err as { message?: unknown }).message === 'string'
          ? (err as { message: string }).message.toLowerCase()
          : '';
  if (name === 'chunkloaderror') return true;
  return CHUNK_ERROR_PATTERNS.some((pattern) => message.includes(pattern));
}

export function attemptSingleChunkReload(pathname: string): boolean {
  if (typeof window === 'undefined') return false;
  const key = `${CHUNK_RELOAD_PREFIX}${pathname}`;
  try {
    if (window.sessionStorage.getItem(key) === '1') {
      return false;
    }
    window.sessionStorage.setItem(key, '1');
  } catch {
    // Restricted storage: fall back to the interactive error boundary instead of reload loops.
    return false;
  }
  window.location.reload();
  return true;
}

export function clearChunkReloadMarker(pathname: string): void {
  if (typeof window === 'undefined') return;
  try {
    window.sessionStorage.removeItem(`${CHUNK_RELOAD_PREFIX}${pathname}`);
  } catch {
    // Ignore storage access errors in restricted browsing modes.
  }
}

export function handleVitePreloadError(event: Event): void {
  const pathname = typeof window !== 'undefined' ? window.location.pathname : '/';
  if (attemptSingleChunkReload(pathname)) {
    event.preventDefault();
  }
}

let preloadListenerRegistered = false;

export function ensureVitePreloadErrorListener(): void {
  if (typeof window === 'undefined' || preloadListenerRegistered) return;
  preloadListenerRegistered = true;
  window.addEventListener('vite:preloadError', handleVitePreloadError);
}

ensureVitePreloadErrorListener();

type ReactLazyComponent =
  Parameters<typeof lazy>[0] extends () => Promise<{ default: infer T }> ? T : never;

export function lazyNamed<TKey extends string, TProps>(
  loader: () => Promise<{ [K in TKey]: ComponentType<TProps> }>,
  exportName: TKey,
): LazyExoticComponent<ComponentType<TProps>> {
  return lazy(async () => {
    const mod = await loader();
    return { default: mod[exportName] as unknown as ReactLazyComponent };
  }) as unknown as LazyExoticComponent<ComponentType<TProps>>;
}
