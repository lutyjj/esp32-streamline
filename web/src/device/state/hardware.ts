/**
 * Writes on Device → Hardware: the name, the board, and what each button and
 * LED does. Each needs the admin key and resolves null when the owner declines
 * to unlock. The device restarts to run as another board; after the others the
 * console reads back where the device reports the change, so a row shows what
 * the device holds.
 */

import * as v from 'valibot';
import {
  type Ack,
  type Board,
  type ButtonAction,
  type LedRole,
  setBoard,
  setButton,
  setLed,
  setName,
} from '../../generated/api';
import { NameSettingsRequest as nameRule } from '../../generated/rules';
import { readAgain } from '../../shared/queries';
import { parseJsonFile } from '../lib/jsonFile';
import { withAccess, withRestart } from './access';
import { readBack } from './device';
import { settingsQuery } from './queries';

async function settingsWrite(write: () => Promise<Ack>): Promise<Ack | null> {
  const done = await withAccess(write);
  if (done) await readAgain(settingsQuery);
  return done;
}

/** Run as the built-in board `id`. */
export function selectBoard(id: string): Promise<Ack | null> {
  return withRestart('the board', () => setBoard({ board_id: id }));
}

/** Run as the board that a file with `text` describes. */
export async function loadBoard(text: string): Promise<Ack | null> {
  const descriptor = parseJsonFile(text) as Board;
  return withRestart('the board', () => setBoard({ descriptor }));
}

export function assignButton(id: string, action: ButtonAction): Promise<Ack | null> {
  return settingsWrite(() => setButton({ id, action }));
}

export function assignLed(id: string, role: LedRole): Promise<Ack | null> {
  return settingsWrite(() => setLed({ id, role }));
}

/** The device repeats its name in mDNS, which expects composed characters. */
export const cleanName = (value: string) => value.trim().normalize();

/** Why the contract refuses `value` as the device's name, or null. */
export function nameProblem(value: string): string | null {
  return v.is(nameRule.entries.name, cleanName(value)) ? null : 'A name has at most 32 characters.';
}

/** The status carries the name to the rail and the tab, so the write reads it back. */
export async function renameDevice(name: string): Promise<Ack | null> {
  const done = await withAccess(() => setName({ name: cleanName(name) }));
  if (done) await readBack();
  return done;
}
