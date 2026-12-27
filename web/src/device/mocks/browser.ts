/**
 * Boot the device console against its fake backend: Mock Service Worker answers the
 * page's API calls. The entry calls this only in Vite's `mock` mode, so production
 * bundles carry none of it. The bridge console needs no mock: dev and e2e run the real
 * bridge.
 */

import { network } from 'virtual:msw';
import { FakeDevice } from './device';
import type { DeviceScenario } from './scenarios';

const SCENARIOS: readonly DeviceScenario[] = ['steady', 'first-boot', 'recovery'];

/** The journey stage the fake device starts in, from `?scenario=`. */
function scenarioFromLocation(): DeviceScenario {
  const requested = new URLSearchParams(window.location.search).get('scenario');
  return SCENARIOS.find((scenario) => scenario === requested) ?? 'steady';
}

export async function startDeviceMock(): Promise<void> {
  const { handlers } = new FakeDevice(scenarioFromLocation());
  network.configure({ handlers, onUnhandledFrame: 'bypass' });
  await network.enable();
}
