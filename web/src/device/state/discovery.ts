/**
 * Bridge discovery on demand: the device browses its network for about three
 * seconds (`GET /api/bridges`) and the console offers each bridge it found as
 * a stream target (`targetForm.ts` fills the form from one).
 */

import { computed } from '@preact/signals';
import { type DiscoveredBridge, listBridges } from '../../generated/api';
import { status } from './device';

/** The device browses only from the home network; on the setup network the form stands alone. */
export const searchOffered = computed(() => status.value?.mode === 'provisioned');

/** Browse once, for the bridges that answered. */
export async function findBridges(): Promise<DiscoveredBridge[]> {
  return (await listBridges()).bridges;
}

/** The bridge console address a bridge advertises, or '' when it advertises none. */
export function bridgeConsoleAddress(bridge: DiscoveredBridge): string {
  return bridge.http_port ? `http://${bridge.host}:${bridge.http_port}/` : '';
}
