import { QueryObserver } from '@tanstack/preact-query';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { LinenProvider, ToastProvider } from 'linen';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { setTransport } from '../../src/bridge/lib/http';
import { forgetBridgeToken, holdBridgeToken } from '../../src/bridge/lib/token';
import { recordingsQuery } from '../../src/bridge/state/queries';
import { record } from '../../src/bridge/state/recordings';
import { Session } from '../../src/bridge/ui/recordings/Session';
import { queryClient } from '../../src/shared/queries';
import { recordingList } from './fixtures';

const key = recordingsQuery.queryKey;
const idle = { ...recordingList(), active: [] };
const [session] = recordingList().active;

beforeEach(() => holdBridgeToken('t'.repeat(16)));
afterEach(() => {
  cleanup();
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

it.each([null, 'side-b.wav'])(
  'reports an interrupted save even with file name %s',
  async (fileName) => {
    queryClient.setQueryData(key, recordingList());
    setTransport(async () =>
      Response.json({
        recording: {
          ...session,
          state: 'interrupted',
          error: 'Disk full',
          file_name: fileName,
          finished_at: '2026-01-01T12:06:04Z',
        },
      }),
    );
    render(
      <LinenProvider>
        <ToastProvider>
          <Session session={session} />
        </ToastProvider>
      </LinenProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Stop and save' }));
    expect(await screen.findByText(/Disk full/)).toBeDefined();
    expect(screen.queryByText(/is saved/)).toBeNull();
    expect(queryClient.getQueryData(key)).toEqual(idle);
  },
);
