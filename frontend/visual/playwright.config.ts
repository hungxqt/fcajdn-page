import path from 'node:path';
import { defineConfig } from '@playwright/test';

/**
 * Visual harness config.
 *   BASE_URL    app under test (default http://localhost:5173)
 *   API_URL     backend used for login and id discovery (default http://localhost:5150)
 *   VISUAL_OUT  output folder for screenshots (default visual/out)
 */
const here = import.meta.dirname;

export default defineConfig({
  testDir: here,
  testMatch: /.*\.shot\.ts$/,
  globalSetup: path.join(here, 'global-setup.ts'),
  outputDir: path.join(here, '.results'),
  fullyParallel: true,
  workers: 3,
  retries: 0,
  timeout: 60_000,
  reporter: [['list']],
  use: {
    baseURL: process.env.BASE_URL ?? 'http://localhost:5173',
    colorScheme: 'light',
    locale: 'vi-VN',
    timezoneId: 'Asia/Ho_Chi_Minh',
    reducedMotion: 'reduce',
    deviceScaleFactor: 1,
  },
  projects: [
    { name: 'w375', use: { viewport: { width: 375, height: 812 } } },
    { name: 'w768', use: { viewport: { width: 768, height: 1024 } } },
    { name: 'w1440', use: { viewport: { width: 1440, height: 900 } } },
    // Ink: pages.shot.ts stores the `ink` preference for these; the dark OS matches it.
    { name: 'w375-ink', use: { viewport: { width: 375, height: 812 }, colorScheme: 'dark' } },
    { name: 'w768-ink', use: { viewport: { width: 768, height: 1024 }, colorScheme: 'dark' } },
    { name: 'w1440-ink', use: { viewport: { width: 1440, height: 900 }, colorScheme: 'dark' } },
  ],
});
