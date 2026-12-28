import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setTransport } from '../../src/bridge/lib/http';
import { forgetBridgeToken, heldToken, holdBridgeToken } from '../../src/bridge/lib/token';
import { unlockWithToken, withToken } from '../../src/bridge/state/access';
import { dismissPairing, makePairingToken, revealedPairing } from '../../src/bridge/state/pairing';
import { recordingsQuery, statusQuery } from '../../src/bridge/state/queries';
import { listRecordings, setTransportMode } from '../../src/generated/bridge';
import { answerCredential, credentialAsked } from '../../src/shared/credentialGate';
import { ApiError } from '../../src/shared/http';
import { queryClient } from '../../src/shared/queries';
import { bridgeStatus, recordingList, SOURCE } from './fixtures';

const TOKEN = 't'.repeat(16);

beforeEach(() => forgetBridgeToken());

afterEach(() => {
  if (credentialAsked.value) answerCredential(false);
  queryClient.clear();
});

async function answerWhenAsked(token: string | null): Promise<void> {
  await vi.waitFor(() => expect(credentialAsked.value).toBe(true));
  if (token) holdBridgeToken(token);
  answerCredential(token !== null);
}

describe('bridge writes', () => {
  it('ask for the token while locked, then write', async () => {
    const write = vi.fn(async () => 'done');
    const done = withToken(write);
    await answerWhenAsked(TOKEN);

    await expect(done).resolves.toBe('done');
    expect(write).toHaveBeenCalledTimes(1);
  });

  it('write nothing when the unlock is declined', async () => {
    const write = vi.fn(async () => 'done');
    const done = withToken(write);
    await answerWhenAsked(null);

    await expect(done).resolves.toBeNull();
    expect(write).not.toHaveBeenCalled();
  });

  it('ask once more when the bridge refuses the token held', async () => {
    holdBridgeToken('stale-token-0000');
    const write = vi
      .fn<() => Promise<string>>()
      .mockRejectedValueOnce(new ApiError(401, 'no'))
      .mockResolvedValueOnce('done');
    const done = withToken(write);
    await answerWhenAsked(TOKEN);

    await expect(done).resolves.toBe('done');
    expect(heldToken.value).toBe(TOKEN);
  });
});

describe('a refused bridge token', () => {
  it.each([
    ['read', listRecordings],
    ['write', () => withToken(() => setTransportMode({ mode: 'cleartext' }))],
  ] as const)('leaves a later unlock alone after a %s', async (_, send) => {
    holdBridgeToken(TOKEN);
    setTransport(async () => Response.json({ error: 'expired' }, { status: 401 }));
    const refused = send();
    forgetBridgeToken();
    holdBridgeToken(TOKEN);
    queryClient.setQueryData(recordingsQuery.queryKey, recordingList());

    await expect(refused).rejects.toMatchObject({ status: 401 });
    expect(heldToken.value).toBe(TOKEN);
    expect(queryClient.getQueryData(recordingsQuery.queryKey)).toBeDefined();
    expect(credentialAsked.value).toBe(false);
  });

  it.each(['current', 'replaced'])(
    'locks only the refused unlock on retry (%s)',
    async (session) => {
      holdBridgeToken(TOKEN);
      const refusal = () => Response.json({ error: 'expired' }, { status: 401 });
      setTransport(async () => refusal());
      const refused = withToken(() => setTransportMode({ mode: 'cleartext' }));
      setTransport(async () => {
        if (session === 'replaced') {
          forgetBridgeToken();
          holdBridgeToken(TOKEN);
        }
        return refusal();
      });
      await answerWhenAsked('replacement-token');

      await expect(refused).rejects.toMatchObject({ status: 401 });
      expect(heldToken.value).toBe(session === 'current' ? '' : TOKEN);
      expect(credentialAsked.value).toBe(false);
    },
  );
});

describe('a bridge whose deployment sets no token', () => {
  it('is never asked for one: the write goes and the bridge refuses it in its own words', async () => {
    queryClient.setQueryData(statusQuery.queryKey, {
      ...bridgeStatus(),
      api_token_configured: false,
    });
    const write = vi.fn(async () => {
      throw new ApiError(503, 'No bridge API token is set.');
    });

    await expect(withToken(write)).rejects.toThrow('No bridge API token is set.');
    expect(write).toHaveBeenCalledTimes(1);
    expect(credentialAsked.value).toBe(false);
  });
});

describe('unlocking', () => {
  it('holds a token only once the bridge accepts it', async () => {
    setTransport(async (request) =>
      request.headers.get('Authorization') === `Bearer ${TOKEN}`
        ? Response.json({ ok: true })
        : Response.json({ error: 'no', field: null }, { status: 401 }),
    );
    await expect(unlockWithToken('wrong-token-0000')).resolves.toBe('rejected');
    expect(heldToken.value).toBe('');
    await expect(unlockWithToken(TOKEN)).resolves.toBe('accepted');
    expect(heldToken.value).toBe(TOKEN);
  });
});

function pairingReply(token: string): Response {
  return Response.json({ source: SOURCE, client_id: 'client', token }, { status: 201 });
}

describe('locking', () => {
  it('takes away a revealed pairing token and the recording list', async () => {
    holdBridgeToken(TOKEN);
    setTransport(async () => pairingReply('pairing-secret'));
    await makePairingToken(SOURCE);
    queryClient.setQueryData(recordingsQuery.queryKey, recordingList());
    expect(revealedPairing.value?.token).toBe('pairing-secret');

    forgetBridgeToken();

    expect(revealedPairing.value).toBeNull();
    expect(queryClient.getQueryData(recordingsQuery.queryKey)).toBeUndefined();
  });

  it.each([
    ['locking', forgetBridgeToken],
    [
      'locking and unlocking again',
      () => {
        forgetBridgeToken();
        holdBridgeToken(TOKEN);
      },
    ],
    ['leaving the source', dismissPairing],
  ] as const)('discards a late pairing response after %s', async (_, dismiss) => {
    holdBridgeToken(TOKEN);
    setTransport(async () => pairingReply('old'));
    const pending = makePairingToken(SOURCE);
    dismiss();

    await pending;
    expect(revealedPairing.value).toBeNull();
  });

  it('keeps the newer pairing token when the first reply arrives last', async () => {
    holdBridgeToken(TOKEN);
    let reply!: (response: Response) => void;
    setTransport(
      () =>
        new Promise((resolve) => {
          reply = resolve;
        }),
    );
    const pending = makePairingToken(SOURCE);
    setTransport(async () => pairingReply('new'));
    await makePairingToken(SOURCE);
    reply(pairingReply('old'));

    await pending;
    expect(revealedPairing.value?.token).toBe('new');
  });

  it('shows the token made after the bridge refuses the previous credential', async () => {
    holdBridgeToken('stale-token-0000');
    setTransport(async () => Response.json({ error: 'no' }, { status: 401 }));
    const pending = makePairingToken(SOURCE);
    setTransport(async () => pairingReply('new'));
    await answerWhenAsked(TOKEN);
    await pending;
    expect(revealedPairing.value?.token).toBe('new');
  });

  it('a failed pairing request takes the token on screen with it, since it may have replaced it', async () => {
    holdBridgeToken(TOKEN);
    revealedPairing.value = { source: SOURCE, client_id: 'client', token: 'earlier' };
    setTransport(async () => Response.json({ error: 'busy', field: null }, { status: 503 }));

    await expect(makePairingToken(SOURCE)).rejects.toThrow('busy');
    expect(revealedPairing.value).toBeNull();
  });
});
