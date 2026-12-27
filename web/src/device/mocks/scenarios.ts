import type { SettingsResponse, StatusResponse } from '../../generated/api';
import { deviceConfig, deviceStatus } from './fixtures';
import { NETWORKS_IN_RANGE, ON_SETUP_NETWORK } from './networks';

/**
 * Where in the journey the fake device starts: `steady` is a provisioned,
 * streaming device; `first-boot` is an unconfigured one on its setup network;
 * `recovery` is a provisioned one that cannot find its saved Wi-Fi and serves
 * its setup network while it retries.
 */
export type DeviceScenario = 'steady' | 'first-boot' | 'recovery';

/** What a device off its home network reports: no capture, nothing sent. */
export const SILENT_METRICS = {
  playing: false,
  sequence: 0,
  packets_total: 0,
  bytes_total: 0,
  peak_abs_left: 0,
  peak_abs_right: 0,
  rms_left: 0,
  rms_right: 0,
};

interface StartingState {
  status: StatusResponse;
  config: SettingsResponse;
  /** The saved Wi-Fi password, which the device never reads back. */
  wifiPassword: string;
}

const STARTING_STATES: Readonly<Record<DeviceScenario, () => StartingState>> = {
  steady: () => {
    const config = deviceConfig();
    return {
      status: deviceStatus({ metrics: { playing: true } }),
      config,
      wifiPassword: NETWORKS_IN_RANGE[config.ssid] ?? '',
    };
  },
  'first-boot': () => ({
    status: deviceStatus({
      mode: 'setup',
      auth_required: false,
      wifi: { ...ON_SETUP_NETWORK, ssid: '' },
      target: { target_host: '' },
      // The contract example streams; an unconfigured device is silent.
      metrics: SILENT_METRICS,
    }),
    config: deviceConfig({ ssid: '', target_host: '' }),
    wifiPassword: '',
  }),
  // The saved network is out of range, so the device serves recovery.
  recovery: () => {
    const config = deviceConfig({ ssid: 'Old router' });
    return {
      status: deviceStatus({
        mode: 'recovery',
        wifi: { ...ON_SETUP_NETWORK, ssid: config.ssid, join_failure: 'network-not-found' },
        diagnostics: {
          last_fallback:
            'v0.9.0: Wi-Fi station connection failed (network-not-found): Wi-Fi connect failed after 3 attempts',
        },
        metrics: SILENT_METRICS,
      }),
      config,
      wifiPassword: 'old password',
    };
  },
};

export function startingState(scenario: DeviceScenario): StartingState {
  const state = STARTING_STATES[scenario]();
  state.status.ota.rollback_available = false;
  state.config.led_roles = [{ id: 'status', role: 'status' }];
  return state;
}
