/**
 * Music Assistant pairing: a token made for one source, shown until another is
 * made, its screen closes or the console locks. Each request replaces the
 * source's pairing secret, so a failed one may have spent the token on screen,
 * which goes before it is sent.
 */

import { effect, signal } from '@preact/signals';
import { createSendspinPairingToken, type SendspinPairingToken } from '../../generated/bridge';
import { heldToken } from '../lib/token';
import { withToken } from './access';

/** The pairing token last made, while it is on screen. */
export const revealedPairing = signal<SendspinPairingToken | null>(null);

let request = 0;
let locks = 0;

/** Leaving the source or asking for another token retires the whole request. */
export function dismissPairing(): void {
  request++;
  revealedPairing.value = null;
}

effect(() => {
  if (heldToken.value === '') {
    locks++;
    revealedPairing.value = null;
  }
});

export async function makePairingToken(source: string): Promise<void> {
  dismissPairing();
  const current = request;
  await withToken(async () => {
    if (current !== request) return;
    // A refusal can prompt for a new unlock. Each attempt belongs to its own unlock.
    const before = locks;
    const made = await createSendspinPairingToken(source);
    if (current === request && before === locks && heldToken.value) revealedPairing.value = made;
  });
}
