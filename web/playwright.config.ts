import { defineConfig, devices } from '@playwright/test';

// Journey specs: the device console against its fake backend (src/device/mocks),
// the bridge console against the real bridge that `make web-e2e` starts
// beside this run, and the flasher beside the site's manifest. The config starts
// its own mock-mode vite server, which proxies bridge routes to STREAMLINE_BRIDGE.
export default defineConfig({
  testDir: 'tests/e2e',
  outputDir: 'test-results',
  reporter: [['line']],
  forbidOnly: true,
  use: {
    baseURL: 'http://127.0.0.1:5173',
  },
  // The screenshots wait for the journeys, which change the one bridge both use, so a
  // screen never shows another test's passing state.
  projects: [
    { name: 'journeys', testIgnore: /design\.spec\.ts/, use: { ...devices['Desktop Chrome'] } },
    {
      name: 'screens',
      testMatch: /design\.spec\.ts/,
      dependencies: ['journeys'],
      use: { ...devices['Desktop Chrome'] },
    },
  ],
  webServer: {
    command: 'pnpm dev --host 127.0.0.1 --strictPort',
    url: 'http://127.0.0.1:5173/',
    env: { VITE_MOCK: '1' },
  },
});
