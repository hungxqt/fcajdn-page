import { loadEnv } from 'vite';
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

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

export default defineConfig(({ mode }) => {
  // Load repo-root .env so FRONTEND_URL / VITE_ALLOWED_HOSTS stay centralized.
  const env = loadEnv(mode, '..', '');
  return {
    plugins: [react()],
    server: {
      port: 5173,
      allowedHosts: collectAllowedHosts(env),
      proxy: {
        '/api': {
          target: 'http://localhost:5150',
          changeOrigin: true,
        },
        '/_ping': {
          target: 'http://localhost:5150',
          changeOrigin: true,
        },
        '/_health': {
          target: 'http://localhost:5150',
          changeOrigin: true,
        },
        '/robots.txt': {
          target: 'http://localhost:5150',
          changeOrigin: true,
        },
        '/sitemap.xml': {
          target: 'http://localhost:5150',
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
      css: {
        include: [/\?raw$/],
      },
    },
  };
});
