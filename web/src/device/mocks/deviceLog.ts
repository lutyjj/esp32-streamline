import type { BootLog, LogsResponse } from '../../generated/api';

/** Lines the fake device's log buffer holds before it evicts the oldest. */
const CAPACITY = 60;

/** What a boot says before the console can reach it. */
const BOOT_LINES = [
  'boot: StreamLine 0.9.0 starting',
  "board: using board descriptor 'ai-thinker-esp32-audio-kit-v2-2-es8388'",
  'wifi: joined Study Wi-Fi, rssi -54',
  'codec: ES8388 ready at 48000 Hz',
  'httpd: console listening on :80',
];

/** How the boot before this one ended, so the previous-boot view has content. */
const PREVIOUS_BOOT_TAIL = [
  'ota: install requested for 0.9.0',
  'ota: downloaded 1904832 bytes',
  'ota: signature verified, boot slot set',
  'system: restarting into the new image',
];

/** The log of this boot, and the one that the last restart left behind. */
export class DeviceLog {
  private lines: string[] = [];
  /** Lines since the boot, with those that the buffer dropped. */
  private written = 0;
  private previous: BootLog | null = null;

  constructor(private boot: number) {
    this.start(boot);
  }

  /** The log of a device that has restarted before. */
  static afterRestart(boot: number): DeviceLog {
    const log = new DeviceLog(boot);
    log.previous = {
      boot: boot - 1,
      first_sequence: 12,
      dropped: 12,
      text: asText([...log.lines, ...PREVIOUS_BOOT_TAIL]),
    };
    return log;
  }

  append(text: string): void {
    this.lines.push(`I (${this.written * 137}) ${text}`);
    this.lines = this.lines.slice(-CAPACITY);
    this.written += 1;
  }

  /** Begin the log of the next boot, and keep the one that ended. */
  restart(boot: number): void {
    this.previous = this.current();
    this.start(boot);
  }

  read(): LogsResponse {
    return { current: this.current(), previous: this.previous };
  }

  private start(boot: number): void {
    this.boot = boot;
    this.lines = [];
    this.written = 0;
    for (const line of BOOT_LINES) this.append(line);
  }

  private current(): BootLog {
    const dropped = this.written - this.lines.length;
    return { boot: this.boot, first_sequence: dropped, dropped, text: asText(this.lines) };
  }
}

function asText(lines: string[]): string {
  return lines.map((line) => `${line}\n`).join('');
}
