/** Recording writes, the download, and how much recording the storage has room for. */

import * as v from 'valibot';
import {
  createRecordingDownloadTicket,
  type DeleteRecordingResult,
  deleteRecording,
  type RecordingCapabilities,
  type RecordingList,
  type RecordingResult,
  type RecordingSnapshot,
  startRecording,
  stopRecording,
} from '../../generated/bridge';
import { StartRecordingRequest } from '../../generated/bridgeRules';
import { queryClient } from '../../shared/queries';
import { tokenEpoch } from '../lib/token';
import { withToken } from './access';
import { type RecordingView, recordingsQuery } from './queries';

type Change = RecordingResult | DeleteRecordingResult;

/** Apply only what the bridge confirmed. A partial file needs a listing before we offer it. */
function applyRecordingChange(list: RecordingView = { active: [] }, result: Change): RecordingView {
  if ('deleted' in result) {
    return 'saved' in list
      ? { ...list, saved: list.saved.filter((file) => file.id !== result.deleted) }
      : list;
  }
  const { recording } = result;
  const active = list.active.filter((item) => item.id !== recording.id);
  if (recording.state === 'complete' && 'saved' in list) {
    return {
      ...list,
      active,
      saved: [recording, ...list.saved.filter((file) => file.id !== recording.id)],
    };
  }
  if (
    recording.state === 'recording' ||
    recording.state === 'waiting-for-audio' ||
    recording.state === 'finalizing'
  ) {
    active.unshift(recording);
  }
  return { ...list, active };
}

function changeRecordings<T extends Change>(write: () => Promise<T>) {
  return withToken(async () => {
    const unlock = tokenEpoch;
    const done = await write();
    if (unlock !== tokenEpoch) return null;
    const { queryKey } = recordingsQuery;
    // A read already in flight can describe the list before this write.
    await queryClient.cancelQueries({ queryKey });
    if (unlock !== tokenEpoch) return null;
    queryClient.setQueryData(queryKey, (list) => applyRecordingChange(list, done));
    void queryClient.invalidateQueries({ queryKey });
    return done;
  });
}

export function record(source: string, title: string) {
  return changeRecordings(() => startRecording({ source, title }));
}

export function stopAndSave(id: string) {
  return changeRecordings(() => stopRecording(id));
}

/** An interrupted save can leave a file that the library cannot yet offer. */
export function stopNotice({ title, state, error }: RecordingSnapshot) {
  if (state === 'complete') return { text: `“${title}” is saved.` };
  if (state === 'empty') return { text: `“${title}” received no audio, so no file was made.` };
  return {
    text: `“${title}” stopped early. ${error ?? 'Check Saved recordings for a partial file.'}`,
    sticky: true,
  };
}

export function remove(id: string) {
  return changeRecordings(() => deleteRecording(id));
}

/**
 * Hand a saved recording to the browser's own download. A one-use ticket
 * stands in for the token, so the file streams without passing through the
 * page; its address is the bridge's, under the page's own prefix.
 */
export async function download(id: string): Promise<boolean> {
  const ticket = await withToken(() => createRecordingDownloadTicket(id));
  if (ticket === null) return false;
  const link = document.createElement('a');
  link.href = new URL(`.${ticket.url}`, document.baseURI).toString();
  link.download = '';
  link.click();
  return true;
}

/**
 * Seconds of audio the storage takes before the bridge stops a recording
 * for want of room: what lies above its floor, at the recording's rate.
 */
export function recordingRoom(list: RecordingList, capabilities: RecordingCapabilities): number {
  const spare = list.storage.free_bytes - capabilities.limits.min_free_bytes;
  return Math.max(0, spare) / capabilities.format.bytes_per_second;
}

const titleRule = StartRecordingRequest.entries.title;

/**
 * Why the contract refuses `value` as a title, or null; `limit` is the
 * bridge's own. The bridge trims a title, so a blank one is none.
 */
export function titleProblem(value: string, limit: number): string | null {
  return v.is(titleRule, value.trim())
    ? null
    : `Name the recording, in at most ${limit} characters.`;
}

/**
 * The source a new recording takes: the one chosen, or the first known while
 * none is. A chosen source that stops streaming is gone, never replaced.
 */
export function recordingSource(
  chosen: string,
  available: readonly string[],
): { source: string; gone: boolean } {
  if (chosen === '') return { source: available[0] ?? '', gone: false };
  return { source: chosen, gone: !available.includes(chosen) };
}
