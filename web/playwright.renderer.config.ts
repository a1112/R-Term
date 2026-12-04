import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './tests',
  testMatch: ['webgl-blocks.spec.ts', 'terminal-fit.spec.ts'],
  timeout: 90_000,
  workers: 1,
  reporter: 'list',
  use: {
    browserName: 'chromium',
    ...(process.env.RTERM_BROWSER_CHANNEL ? { channel: process.env.RTERM_BROWSER_CHANNEL } : {}),
    headless: true,
    deviceScaleFactor: 1,
    viewport: { width: 800, height: 400 },
    baseURL: 'http://127.0.0.1:5179',
    launchOptions: { args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] },
  },
  webServer: {
    command: 'npm exec vite -- --host 127.0.0.1 --port 5179 --strictPort',
    url: 'http://127.0.0.1:5179/tests/fixtures/renderer.html',
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
