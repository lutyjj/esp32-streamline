/**
 * Whether the device answers on this browser's network. A device that left
 * answers nothing; each status read counts down an absence, and the read that
 * ends it is answered by the device as it came back.
 */
export class Presence {
  /** Status reads before the device answers again; Infinity once it left for good. */
  private absentReads = 0;
  /** What the device looks like when it answers again. */
  private onReturn: (() => void) | null = null;

  get away(): boolean {
    return this.absentReads > 0;
  }

  /** Leave for `reads` status reads, or for good. */
  leave(reads: number, onReturn: (() => void) | null = null): void {
    this.absentReads = reads;
    this.onReturn = onReturn;
  }

  answers(request: Request): boolean {
    if (!this.away) return true;
    if (new URL(request.url).pathname !== '/api/status') return false;
    this.absentReads -= 1;
    if (this.away) return false;
    this.onReturn?.();
    this.onReturn = null;
    return true;
  }
}
