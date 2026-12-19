import { loadEnv } from 'vite';
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath, URL } from 'node:url';

function extractHostname(rawUrl: string): string | null {
  const schemeEnd = rawUrl.indexOf('://');
  if (schemeEnd === -1) return null;
  const afterScheme = rawUrl.slice(schemeEnd + 3);
  const authority = afterScheme.split(/[/?#]/, 1)[0] ?? '';
  const hostPort = authority.includes('@')
    ? authority.slice(authority.lastIndexOf('@') + 1)
    : authority;
  if (!hostPort) return null;
  if (hostPort.startsWith('[')) {
    const close = hostPort.indexOf(']');
    return close === -1 ? null : hostPort.slice(1, close).toLowerCase();
  }
  const colon = hostPort.indexOf(':');
  const host = (colon === -1 ? hostPort : hostPort.slice(0, colon)).trim().toLowerCase();
  return host || null;
}

function collectAllowedHosts(env: Record<string, string>): string[] | true {
  const rawExtras = (env.VITE_ALLOWED_HOSTS ?? '').trim();
  if (rawExtras === 'true') return true;

  const hosts = new Set<string>();
  const frontendHost = extractHostname((env.FRONTEND_URL ?? '').trim());
  if (frontendHost) hosts.add(frontendHost);
  for (const entry of rawExtras.split(',')) {
    const cleaned = entry.trim().toLowerCase();
    if (cleaned) hosts.add(cleaned);
  }
  return Array.from(hosts);
}

function resolvePublicImageUrl(rawOrigin: string | undefined): string {
  const origin = rawOrigin?.trim();
  if (!origin) return '/brand/fcaj-danang-og.png';

  const parsed = new URL(origin);
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
    throw new Error('VITE_PUBLIC_ORIGIN must use http:// or https://');
  }
  return new URL('/brand/fcaj-danang-og.png', parsed).toString();
}

export default defineConfig(({ mode }) => {
  // Load repo-root settings, then allow frontend-specific VITE_* overrides.
  const env = { ...loadEnv(mode, '..', ''), ...loadEnv(mode, '.', '') };
  const publicImageUrl = resolvePublicImageUrl(env.VITE_PUBLIC_ORIGIN);
  // Backend for the dev and preview proxies (preview.proxy defaults to server.proxy).
  const apiTarget = env.VITE_DEV_PROXY_TARGET?.trim() || 'http://localhost:5150';
  return {
    plugins: [
      react(),
      tailwindcss(),
      {
        name: 'public-origin-meta',
        transformIndexHtml(html) {
          return html.replaceAll('__PUBLIC_OG_IMAGE__', publicImageUrl);
        },
      },
    ],
    resolve: {
      alias: {
        '@': fileURLToPath(new URL('./src', import.meta.url)),
      },
    },
    server: {
      port: 5173,
      allowedHosts: collectAllowedHosts(env),
      // Vitest only: the token staleness test reads docs/UI_DESIGN/tokens.json (outside the
      // frontend root). The dev server keeps Vite's default allow-list.
      ...(mode === 'test' ? { fs: { allow: ['.', '../docs/UI_DESIGN'] } } : {}),
      proxy: {
        '/api/v1/events/stream': {
          target: apiTarget,
          changeOrigin: true,
          timeout: 0,
          proxyTimeout: 0,
        },
        '/api': {
          target: apiTarget,
          changeOrigin: true,
        },
        '/_ping': {
          target: apiTarget,
          changeOrigin: true,
        },
        '/_health': {
          target: apiTarget,
          changeOrigin: true,
        },
        '/robots.txt': {
          target: apiTarget,
          changeOrigin: true,
        },
        '/sitemap.xml': {
          target: apiTarget,
          changeOrigin: true,
        },
        // Rendered by the backend with settings.theme.ink_theme_enabled (src/controllers/theme_init.rs).
        '/theme-init.js': {
          target: apiTarget,
          changeOrigin: true,
        },
      },
    },
    build: {
      outDir: 'dist',
      emptyOutDir: true,
      sourcemap: false,
      assetsInlineLimit: 0,
    },
    test: {
      include: ['src/**/*.{test,spec}.{ts,tsx}'],
      environment: 'jsdom',
      globals: true,
      setupFiles: ['./src/test/setup.ts'],
      maxWorkers: 4,
      testTimeout: 30_000,
      // Token tests (src/styles/tokens) compare generated files as `?raw` text; without
      // this Vitest returns CSS `?raw` imports as empty strings.
      css: { include: [/\.css\?raw$/] },
    },
  };
});
