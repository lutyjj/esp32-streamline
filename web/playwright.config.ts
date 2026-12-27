import { defineConfig, devices } from '@playwright/test';
import { demoBridge } from './tests/e2e/demoBridge';

const chrome = devices['Desktop Chrome'];

// The device console runs against its fake backend (src/device/mocks), the bridge
// console against a real bridge, and the flasher beside the site's manifest.
export default defineConfig({
  testDir: 'tests/e2e',
  outputDir: 'test-results',
  reporter: [['line']],
  forbidOnly: true,
  use: {
    baseURL: 'http://127.0.0.1:5173',
  },
  // The bridge's journeys change the one bridge, so they run in order, and the
  // screenshots wait for them to never show another test's passing state.
  projects: [
    {
      name: 'device',
      testMatch: ['device.spec.ts', 'flasher.spec.ts'],
      fullyParallel: true,
      use: chrome,
    },
    { name: 'bridge', testMatch: 'bridge.spec.ts', use: chrome },
    {
      name: 'screens',
      testMatch: 'design.spec.ts',
      dependencies: ['bridge'],
      fullyParallel: true,
      use: chrome,
    },
  ],
  webServer: [
    {
      command: 'demo-bridge',
      url: `http://${demoBridge.address}/health`,
      env: { STREAMLINE_API_TOKEN: demoBridge.token },
      gracefulShutdown: { signal: 'SIGTERM', timeout: 10_000 },
    },
    {
      command: 'node --run dev -- --host 127.0.0.1 --strictPort',
      url: 'http://127.0.0.1:5173/',
      env: { VITE_MOCK: '1', STREAMLINE_BRIDGE: demoBridge.address },
    },
  ],
});
