import type { StatusResponse } from '../../generated/api';

type Wifi = StatusResponse['wifi'];
export type JoinFailure = NonNullable<Wifi['join_failure']>;

/**
 * The networks the fake device can reach, with the password each takes; null
 * is an open network. A join elsewhere fails the way the firmware reports it.
 */
export const NETWORKS_IN_RANGE: Readonly<Record<string, string | null>> = {
  home: 'correct horse',
  'Cafe guest': null,
};

/** The Wi-Fi fields of a device on its setup network, as the firmware reports them. */
export const ON_SETUP_NETWORK = { sta_ip: '', ap_ip: '192.168.71.1', rssi_dbm: 0 };

/** The Wi-Fi fields of a device that joined a network. */
export const ON_HOME_NETWORK = {
  sta_ip: '192.0.2.10',
  ap_ip: '',
  rssi_dbm: -55,
  join_failure: null,
};

/** Why joining `ssid` fails, or null when it works. */
export function joinFailure(ssid: string, open: boolean, password: string): JoinFailure | null {
  if (!(ssid in NETWORKS_IN_RANGE)) return 'network-not-found';
  const needed = NETWORKS_IN_RANGE[ssid];
  if ((needed === null) !== open) return 'security-mismatch';
  if (needed !== null && password !== needed) return 'credentials-rejected';
  return null;
}
