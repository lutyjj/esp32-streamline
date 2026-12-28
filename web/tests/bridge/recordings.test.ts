import { QueryObserver } from '@tanstack/preact-query';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { setTransport } from '../../src/bridge/lib/http';
import { forgetBridgeToken, holdBridgeToken } from '../../src/bridge/lib/token';
import { recordingsQuery } from '../../src/bridge/state/queries';
import { record, stopAndSave } from '../../src/bridge/state/recordings';
import { queryClient } from '../../src/shared/queries';
import { recordingList } from './fixtures';

const key = recordingsQuery.queryKey;
const idle = { ...recordingList(), active: [] };
const [session] = recordingList().active;

beforeEach(() => holdBridgeToken('t'.repeat(16)));
afterEach(() => {
  forgetBridgeToken();
  queryClient.clear();
});

it('keeps Stop available when a refresh fails after Start', async () => {
  queryClient.setQueryData(key, idle);
  const observer = new QueryObserver(queryClient, recordingsQuery);
  const unsubscribe = observer.subscribe(() => undefined);
  setTransport(async (request) =>
    request.method === 'POST'
      ? Response.json({ recording: session }, { status: 201 })
      : Response.json({ error: 'unavailable' }, { status: 503 }),
  );
  try {
    await record(session.source, session.title);
    await vi.waitFor(() => expect(observer.getCurrentResult().isRefetchError).toBe(true));
    expect(observer.getCurrentResult().data).toEqual({ ...idle, active: [session] });
    setTransport(async () => Response.json(recordingList()));
    await observer.refetch();
    expect(observer.getCurrentResult().isSuccess).toBe(true);
  } finally {
    unsubscribe();
  }
});

it('keeps a recording started from Sources when the previous list arrives late', async () => {
  let reply!: (response: Response) => void;
  setTransport(
    () =>
      new Promise((resolve) => {
        reply = resolve;
      }),
  );
  const previous = queryClient.query(recordingsQuery).catch(() => undefined);
  setTransport(async () => Response.json({ recording: session }, { status: 201 }));
  await record(session.source, session.title);
  reply(Response.json(idle));
  await previous;
  expect(queryClient.getQueryData(key)?.active).toEqual([session]);
});

it('does not restore private recordings after lock', async () => {
  setTransport(async (request) =>
    request.method === 'POST'
      ? Response.json({ recording: session }, { status: 201 })
      : Response.json(recordingList()),
  );
  const started = record(session.source, session.title);
  forgetBridgeToken();
  await started;
  expect(queryClient.getQueryData(key)).toBeUndefined();
});

it('does not offer an interrupted recording as a download before the bridge lists it', async () => {
  queryClient.setQueryData(key, recordingList());
  setTransport(async () =>
    Response.json({
      recording: {
        ...session,
        state: 'interrupted',
        error: 'Disk full',
        file_name: 'side-b.wav',
        finished_at: '2026-01-01T12:06:04Z',
      },
    }),
  );
  await stopAndSave(session.id);
  expect(queryClient.getQueryData(key)).toEqual(idle);
});
