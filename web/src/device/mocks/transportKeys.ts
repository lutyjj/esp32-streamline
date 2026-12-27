import type { JsonBodyType } from 'msw';
import type {
  StatusResponse,
  TransportKeyResponse,
  TransportMode,
  TransportStatus,
} from '../../generated/api';
import { refuse } from './refuse';

/** The firmware's refusal of a key write that needs a staged key; key-state refusals are 409. */
const NO_PENDING_KEY = 'no pending PCM transport key exists';

/** The transport mode, and the key's way from staged over verified to active. */
export class TransportKeys {
  constructor(
    private readonly transport: TransportStatus,
    private readonly target: StatusResponse['target'],
    /** Keys made so far. Every key differs, also after a factory reset. */
    public made = 0,
  ) {}

  /** A new mode restarts the device; the same one does not. */
  setMode(mode: TransportMode): JsonBodyType {
    if (mode === this.transport.mode) return { ok: true };
    this.applyMode(mode);
    return { ok: true, rebooting: true };
  }

  stage(): TransportKeyResponse | Response {
    if (this.transport.pending_key_id) {
      return refuse(409, 'a pending PCM transport key already exists');
    }
    this.made += 1;
    const serial = this.made.toString(16);
    this.transport.pending_key_id = `eli1-${serial.padStart(32, '0')}`;
    this.transport.pending_verified = false;
    return { key_id: this.transport.pending_key_id, psk: serial.padStart(64, '0') };
  }

  verify(): JsonBodyType | Response {
    if (!this.transport.pending_key_id) return refuse(409, NO_PENDING_KEY);
    this.transport.pending_verified = true;
    return { ok: true };
  }

  activate(): JsonBodyType | Response {
    if (!this.transport.pending_key_id) return refuse(409, NO_PENDING_KEY);
    if (!this.transport.pending_verified) {
      return refuse(409, 'pending PCM transport key has not been verified');
    }
    this.transport.active_key_id = this.transport.pending_key_id;
    this.forgetPending();
    this.applyMode('tls-psk');
    return { ok: true, rebooting: true };
  }

  discard(): JsonBodyType | Response {
    if (!this.transport.pending_key_id) return refuse(409, NO_PENDING_KEY);
    this.forgetPending();
    return { ok: true };
  }

  /** Recovery keeps only the active key and stages a new one beside it. */
  recover(): TransportKeyResponse | Response {
    this.applyMode('cleartext');
    this.forgetPending();
    return this.stage();
  }

  private applyMode(mode: TransportMode): void {
    this.transport.mode = mode;
    this.target.transport = mode;
  }

  private forgetPending(): void {
    this.transport.pending_key_id = null;
    this.transport.pending_verified = false;
  }
}
