import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  timeout: 45_000,
  expect: {
    timeout: 10_000,
  },
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : [['list']],
  use: {
    baseURL: process.env.E2E_BASE_URL ?? 'http://127.0.0.1:5150',
    locale: 'vi-VN',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
    {
      // The theme-relevant specs again with a dark OS: the default System preference resolves to Ink.
      name: 'chromium-ink',
      use: { ...devices['Desktop Chrome'], colorScheme: 'dark' },
      testMatch: /(csp-and-routes|mobile-viewport|share-cards|live-polls|lucky-draw|kiosk-and-badges|feedback-qr\.mock|multi-account|leaderboard|admin-feature-switches)\.spec\.ts/,
    },
  ],
});
