import type { JsonBodyType } from 'msw';
import type { StatusResponse } from '../../generated/api';
import { refuse } from './refuse';

/** The newest release the fake knows, and the version a custom image lands on. */
const NEWEST_VERSION = '0.5.0-mock';

/** Updates, checks and the rollback. Each status poll plays one phase. */
export class FirmwareUpdates {
  private phases: Array<() => void> = [];

  constructor(
    private readonly status: StatusResponse,
    /** Restarts the device, which applies the change before it answers again. */
    private readonly restartWith: (change: () => void) => void,
  ) {}

  /** Play the next phase of a running update or check. */
  advance(): void {
    this.phases.shift()?.();
  }

  /** Install `url`, or the latest release without one, and end on the new image. */
  install(url: string | null | undefined): JsonBodyType {
    const { ota, firmware_version: from } = this.status;
    const release = ota.latest_version && ota.latest_version !== from ? ota.latest_version : '';
    const target = !url && release ? release : NEWEST_VERSION;
    ota.busy = true;
    ota.bytes_total = 1_500_000;
    ota.bytes_written = 0;
    ota.phase = 'downloading';
    ota.message = 'audio paused while the update installs';
    this.phases = [
      () => {
        ota.bytes_written = 750_000;
      },
      () => {
        ota.bytes_written = ota.bytes_total;
        ota.phase = 'verifying';
      },
      () => {
        ota.phase = 'installed';
        ota.message = 'Restarting into the new image';
      },
      () =>
        this.restartWith(() => {
          this.status.firmware_version = target;
          ota.last_result = 'installed';
          ota.busy = false;
          ota.phase = 'idle';
          ota.message = '';
          ota.rollback_available = true;
          ota.rollback_version = from;
          ota.running_slot = otherSlot(ota.running_slot);
        }),
    ];
    return { ok: true, started: true };
  }

  /** A check runs beside the polls and ends in its verdict. */
  check(): JsonBodyType {
    const { ota } = this.status;
    ota.busy = true;
    ota.phase = 'checking';
    ota.message = 'checking for a newer release';
    this.phases = [
      // One poll sees the check under way.
      () => undefined,
      () => {
        const newer = this.status.firmware_version !== NEWEST_VERSION;
        ota.busy = false;
        ota.latest_version = NEWEST_VERSION;
        ota.phase = newer ? 'update-available' : 'up-to-date';
        ota.message = newer
          ? `v${NEWEST_VERSION} is available`
          : `v${NEWEST_VERSION} is the latest release`;
      },
    ];
    return { ok: true, started: true };
  }

  rollBack(): JsonBodyType | Response {
    const { ota } = this.status;
    if (!ota.rollback_available) return refuse(400, 'no previous image to roll back to');
    this.status.firmware_version = ota.rollback_version;
    ota.last_result = 'rolled-back';
    ota.running_slot = otherSlot(ota.running_slot);
    ota.rollback_available = false;
    ota.rollback_version = '';
    return { ok: true, rebooting: true };
  }
}

/** The OTA slot an install writes and a rollback boots. */
function otherSlot(slot: string): string {
  return slot === 'ota_0' ? 'ota_1' : 'ota_0';
}
