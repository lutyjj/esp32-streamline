/**
 * In-memory fake device behind the generated device API. Reads serve one
 * state model and writes persist into it, as the firmware does: a comment
 * that starts with "Like the firmware" names what it copies. Writes check
 * their bodies against the contract's generated rules. The generated handlers
 * answer every operation the fake does not keep state for.
 */

import { type HttpHandler, HttpResponse, http, type JsonBodyType } from 'msw';
import * as v from 'valibot';
import contract from '../../../../docs/openapi.json';
import type {
  AudioProfileCatalog,
  BoardCatalogResponse,
  DiscoveredBridge,
  GetOpenapi200,
  LogsResponse,
  SettingsResponse,
  StatusResponse,
} from '../../generated/api';
import {
  getGetCoredumpMockHandler,
  getGetHealthMockHandler,
  getGetMetricsMockHandler,
  getGetOpenapiMockHandler,
  getListBoardsMockHandler,
  getStreamLineDeviceAPIMock,
} from '../../generated/api.msw';
import { AUTHENTICATED_READS, RESTARTING_WRITES } from '../../generated/facts';
import * as rules from '../../generated/rules';
import { DeviceLog } from './deviceLog';
import { DigestLogin } from './digestLogin';
import { FirmwareUpdates } from './firmwareUpdates';
import { deviceStatus, discoveredBridges, setupNetwork } from './fixtures';
import { type JoinFailure, joinFailure, ON_HOME_NETWORK, ON_SETUP_NETWORK } from './networks';
import { Presence } from './presence';
import { refuse } from './refuse';
import { type DeviceScenario, SILENT_METRICS, startingState } from './scenarios';
import { TransportKeys } from './transportKeys';

/**
 * The admin key the fake device accepts once provisioned: the canonical
 * 48-hex shape, built from a repeated character so secret scanners see no
 * entropy in a test key.
 */
export const MOCK_ADMIN_KEY = 'a'.repeat(48);

/** A stored crash dump's size, as the diagnostics guide shows one. */
const MOCK_COREDUMP_BYTES = 23_972;

/** Deterministic peak-level sweep, one step per status poll. */
const PEAK_STEPS = [30800, 24500, 28100, 21900, 26400, 31200];

/** Status reads the device stays silent for while it restarts and tries a network. */
const JOIN_ATTEMPT_READS = 4;

/** Status reads until a restarted device answers again; the last one is answered. */
const RESTART_READS = 2;

/** The codec check of a board whose codec answered, and of one whose did not. */
const CODEC_RUNS = {
  status: 'ok',
  severity: 'ok',
  detail: 'The audio codec answered.',
  remedy: null,
} as const;
const CODEC_SILENT = {
  status: 'fail',
  severity: 'blocking',
  detail: 'The audio codec did not answer.',
  remedy: 'Check the board selection, then restart the device.',
} as const;

export class FakeDevice {
  readonly handlers: HttpHandler[];
  /** What a browse of the device's network finds; tests replace it. */
  bridges: DiscoveredBridge[] = discoveredBridges();

  /** Whether the source plays into the input; a quiet input is gated to silence records. */
  set inputPlaying(playing: boolean) {
    this.status.metrics.playing = playing;
  }

  /** Whether the codec started; a device without it applies new levels at its next start. */
  set codecRunning(running: boolean) {
    const codec = this.status.health.checks.find((check) => check.id === 'codec');
    if (codec) {
      Object.assign(codec, running ? CODEC_RUNS : CODEC_SILENT);
    }
    this.status.health.status = running ? 'ok' : 'blocking';
  }
  private status!: StatusResponse;
  private config!: SettingsResponse;
  private profiles!: AudioProfileCatalog;
  private log!: DeviceLog;
  private login!: DigestLogin;
  private transportKeys!: TransportKeys;
  private updates!: FirmwareUpdates;
  private readonly presence = new Presence();
  /** The saved Wi-Fi password, which the device never reads back. */
  private wifiPassword!: string;
  private poll = 0;
  /** The stored crash dump's bytes; null while none is stored. */
  private coredump: ArrayBuffer | null = null;
  private readonly builtInBoard = deviceStatus().board;
  /** The setup network's credentials, stable for the device's life. */
  private readonly setupNetwork = setupNetwork();

  constructor(scenario: DeviceScenario = 'steady') {
    this.reset(scenario);
    this.handlers = [
      this.gate(),
      http.get('*/api/status', () => HttpResponse.json(this.nextStatus())),
      http.get('*/api/settings', () => HttpResponse.json(this.config)),
      http.get('*/api/audio-profiles', () => HttpResponse.json(this.profiles)),
      // Like the firmware, browse only from the home network.
      http.get('*/api/bridges', () =>
        this.status.mode === 'provisioned'
          ? HttpResponse.json({ bridges: this.bridges })
          : refuse(503, 'bridge discovery needs the home network'),
      ),
      http.get('*/api/logs', () => HttpResponse.json(this.nextLog())),
      http.get('*/api/coredump/image', () =>
        this.coredump
          ? new HttpResponse(this.coredump, {
              headers: { 'Content-Type': 'application/octet-stream' },
            })
          : refuse(404, 'no crash dump is stored'),
      ),
      getGetCoredumpMockHandler(() => ({
        present: this.coredump !== null,
        size_bytes: this.coredump?.byteLength ?? 0,
      })),
      getGetHealthMockHandler(() => this.status.health),
      getListBoardsMockHandler(() => this.boards()),
      getGetMetricsMockHandler(() => this.metricsText()),
      getGetOpenapiMockHandler(contract as GetOpenapi200),
      this.write('delete', '/api/coredump', null, () => {
        this.coredump = null;
        return { ok: true };
      }),
      this.write('post', '/api/unlock', null, () => ({ ok: true })),
      this.write('put', '/api/settings/wifi', rules.WifiSettingsRequest, (body) => this.join(body)),
      this.write('put', '/api/settings/target', rules.TargetSettingsRequest, (body) => {
        this.config.target_host = body.target_host;
        this.config.target_port = body.target_port ?? this.config.target_port;
        this.status.target.target_host = this.config.target_host;
        this.status.target.target_port = this.config.target_port;
        // Like the firmware: a boot applies the target, and setup mode keeps it
        // staged for commissioning instead of restarting.
        return this.status.mode === 'setup' ? { ok: true } : { ok: true, rebooting: true };
      }),
      this.write('put', '/api/settings/name', rules.NameSettingsRequest, (body) => {
        this.config.device_name = body.name;
        this.status.device_name = this.config.device_name;
        return { ok: true };
      }),
      this.write('put', '/api/settings/audio', rules.AudioSettings, (audio) => {
        this.config.audio = audio;
        Object.assign(this.status.audio, audio);
        // Like the firmware: levels set by hand are no profile's.
        this.profiles.active_profile_id = null;
        return this.levelsApplied();
      }),
      this.write(
        'put',
        '/api/settings/analog-passthrough',
        rules.AnalogPassthroughSettingsRequest,
        ({ enabled }) => {
          this.config.analog_passthrough_enabled = enabled;
          this.status.analog_passthrough.enabled = enabled;
          // Setup mode runs no codec, so the route waits for commissioning.
          this.status.analog_passthrough.active = enabled && this.status.mode !== 'setup';
          return { ok: true };
        },
      ),
      this.write('put', '/api/settings/led', rules.LedSettingsRequest, (body) => {
        const led = this.config.led_roles.find((role) => role.id === body.id);
        if (!led) return refuse(400, 'This board has no such LED.', 'id');
        led.role = body.role;
        return { ok: true };
      }),
      this.write('put', '/api/settings/button', rules.ButtonSettingsRequest, (body) => {
        const button = this.config.button_actions.find((entry) => entry.id === body.id);
        if (!button) return refuse(400, 'This board has no such button.', 'id');
        button.action = body.action;
        return { ok: true };
      }),
      this.write('put', '/api/stream', rules.StreamRequest, ({ enabled }) => {
        this.status.stream.enabled = enabled;
        return { ok: true };
      }),
      this.write('put', '/api/settings/board', rules.BoardSettingsRequest, (body) =>
        this.selectBoard(body),
      ),
      this.write('put', '/api/audio-profiles', rules.AudioProfileCatalog, (catalog) =>
        this.replaceProfiles(catalog),
      ),
      this.write('put', '/api/audio-profiles/active', rules.ActiveAudioProfileRequest, (body) =>
        this.activateProfile(body.profile_id ?? null),
      ),
      this.write('put', '/api/settings/admin-key', rules.AdminKeySettingsRequest, (body) => {
        this.login.adminKey = body.admin_key;
        return { ok: true };
      }),
      this.write('put', '/api/settings/firmware', rules.FirmwareSettingsRequest, (body) => {
        this.config.auto_update_schedule = body.auto_update_schedule;
        return { ok: true };
      }),
      this.write('put', '/api/transport/mode', rules.TransportModeRequest, ({ mode }) =>
        this.transportKeys.setMode(mode),
      ),
      this.write('post', '/api/transport/keys/stage', null, () => this.transportKeys.stage()),
      this.write('post', '/api/transport/keys/verify', null, () => this.transportKeys.verify()),
      this.write('post', '/api/transport/keys/activate', null, () => this.transportKeys.activate()),
      this.write('post', '/api/transport/keys/discard', null, () => this.transportKeys.discard()),
      this.write('post', '/api/transport/recover', null, () => this.transportKeys.recover()),
      this.write('post', '/api/ota/update', rules.InstallUpdateRequest, ({ url }) =>
        this.updates.install(url),
      ),
      this.write('post', '/api/ota/check', null, () => this.updates.check()),
      this.write('post', '/api/ota/rollback', null, () => this.updates.rollBack()),
      this.write('post', '/api/restart', null, () => ({ ok: true, rebooting: true })),
      // Reset erases the configuration but keeps the setup password: it is
      // device identity, and the response repeats the label credentials.
      this.write('post', '/api/factory-reset', null, () => {
        this.reset('first-boot');
        return { rebooting: true, setup_network: this.setupNetwork };
      }),
      // Any other operation answers as the contract's examples say.
      ...getStreamLineDeviceAPIMock(),
    ];
  }

  private reset(scenario: DeviceScenario): void {
    // A factory reset keeps counting boots, as the firmware's boot id does.
    const boot = this.status ? this.status.system.boot : null;
    // A device in use has panicked once; a reset erases the dump with the rest.
    this.coredump = scenario === 'steady' ? elfImage(MOCK_COREDUMP_BYTES) : null;
    const { status, config, wifiPassword } = startingState(scenario);
    if (boot !== null) status.system.boot = boot;
    this.status = status;
    this.config = config;
    this.wifiPassword = wifiPassword;
    this.login = new DigestLogin(scenario === 'first-boot' ? null : MOCK_ADMIN_KEY);
    this.transportKeys = new TransportKeys(
      config.transport,
      status.target,
      this.transportKeys?.made,
    );
    this.updates = new FirmwareUpdates(status, (change) =>
      this.presence.leave(RESTART_READS, () => {
        this.restart();
        change();
      }),
    );
    // A provisioned device has restarted at least once, a new one has not.
    this.log =
      scenario === 'steady'
        ? DeviceLog.afterRestart(status.system.boot)
        : new DeviceLog(status.system.boot);
    this.forgetProfiles();
  }

  /** Profiles belong to one board, so another board starts without any. */
  private forgetProfiles(): void {
    this.profiles = {
      board_id: this.status.board.id,
      schema_version: 1,
      profiles: [],
      active_profile_id: null,
    };
  }

  /**
   * In front of every handler: a device away from this browser's network
   * answers nothing, a request that needs the admin key gets the challenge
   * without it, and a write that can restart the device waits for a busy
   * update. A request that passes goes on to its operation's handler.
   */
  private gate(): HttpHandler {
    return http.all('*/api/*', ({ request }) => {
      if (!this.presence.answers(request)) return HttpResponse.error();
      const path = new URL(request.url).pathname;
      const denied =
        request.method !== 'GET' || AUTHENTICATED_READS.has(path) ? this.login.deny(request) : null;
      if (denied) return denied;
      if (this.status.ota.busy && RESTARTING_WRITES.has(path)) {
        return refuse(409, 'a firmware update or check is in progress; retry after it finishes');
      }
      return undefined;
    });
  }

  /**
   * A write: its body checked against the contract's rule, as the firmware
   * refuses a request that breaks it, then applied. The result may be an error
   * `HttpResponse`.
   */
  private write<T>(
    method: 'post' | 'put' | 'delete',
    path: string,
    rule: v.GenericSchema<unknown, T> | null,
    apply: (body: T) => JsonBodyType | Response,
  ): HttpHandler {
    return http[method](`*${path}`, async ({ request }) => {
      let body = undefined as T;
      if (rule) {
        const checked = v.safeParse(rule, await request.json().catch(() => undefined));
        if (!checked.success) {
          const [issue] = checked.issues;
          const field = issue.path?.[0]?.key;
          return refuse(400, issue.message, typeof field === 'string' ? field : null);
        }
        body = checked.output;
      }
      const result = apply(body);
      if (result instanceof Response) return result;
      if ((result as { rebooting?: boolean } | null)?.rebooting) this.boot();
      return HttpResponse.json(result);
    });
  }

  /** A restarting write: silent while it restarts, unless a join already took it away. */
  private boot(): void {
    if (!this.presence.away) this.presence.leave(RESTART_READS);
    this.restart();
  }

  /**
   * A new boot: a new boot id, uptime from zero, streaming resumed, and the
   * log of the boot that ended kept as the previous one.
   */
  private restart(): void {
    this.status.system.boot += 1;
    this.status.system.uptime_seconds = 0;
    this.status.stream.enabled = true;
    this.log.restart(this.status.system.boot);
  }

  /** One status poll: audio moves while playing, and pending OTA phases advance. */
  private nextStatus(): StatusResponse {
    const metrics = this.status.metrics;
    metrics.sequence += 100;
    if (
      this.status.stream.enabled &&
      this.config.target_host &&
      this.status.mode === 'provisioned'
    ) {
      metrics.packets_total += 100;
      if (metrics.playing) metrics.bytes_total += 102400;
      else metrics.silence_packets_total += 100;
    }
    if (metrics.playing) {
      const peak = PEAK_STEPS[this.poll % PEAK_STEPS.length];
      metrics.peak_abs_left = peak;
      metrics.peak_abs_right = peak - 900;
      metrics.rms_left = Math.round(peak * 0.55);
      metrics.rms_right = Math.round(peak * 0.52);
    }
    this.status.system.uptime_seconds += 2;
    this.poll += 1;
    this.updates.advance();
    return this.status;
  }

  /**
   * First contact, a recovery change and a change from the home network share
   * this write: save Wi-Fi, adopt a supplied admin key, restart and join. A
   * join that works takes the device off a setup network for good; one that
   * fails brings it back there, after a restart and three attempts, with the
   * cause. From the home network, only a new password for the same network
   * brings it back to this browser.
   */
  private join(body: v.InferOutput<typeof rules.WifiSettingsRequest>): JsonBodyType | Response {
    const ssid = body.ssid.trim();
    if (!ssid) return refuse(400, 'A network name is required.', 'ssid');
    // Like the firmware: only `open_network` makes a network open, and a request
    // without a password keeps a stored one, which a saved open network lacks.
    const open = body.open_network;
    if (open && body.password) {
      return refuse(400, 'An open network has no password.', 'password');
    }
    const storedPassword = this.config.ssid !== '' && !this.config.open_network;
    if (!open && !body.password && !storedPassword) {
      return refuse(
        400,
        'A protected network needs its password; the device stores none.',
        'password',
      );
    }
    if (body.admin_key) this.login.adminKey = body.admin_key;
    const fromHome = this.status.mode === 'provisioned';
    const sameNetwork = ssid === this.config.ssid;
    this.wifiPassword = open ? '' : body.password || this.wifiPassword;
    this.config.ssid = ssid;
    this.config.open_network = open;
    // An absent target keeps the stored one; an empty host clears it.
    if (body.target_host !== undefined && body.target_host !== null) {
      this.config.target_host = body.target_host;
      this.config.target_port = body.target_port ?? this.config.target_port;
      this.status.target.target_host = this.config.target_host;
      this.status.target.target_port = this.config.target_port;
    }
    this.status.auth_required = this.login.adminKey !== null;
    const failure = joinFailure(ssid, open, this.wifiPassword);
    if (failure) {
      if (fromHome) this.presence.leave(Number.POSITIVE_INFINITY);
      else this.presence.leave(JOIN_ATTEMPT_READS, () => this.recover(failure));
    } else if (fromHome && sameNetwork) {
      this.joined();
    } else {
      this.presence.leave(Number.POSITIVE_INFINITY);
    }
    return { ok: true, rebooting: true };
  }

  private joined(): void {
    this.status.mode = 'provisioned';
    Object.assign(this.status.wifi, { ...ON_HOME_NETWORK, ssid: this.config.ssid });
  }

  /** Back on the setup network beside a station that keeps retrying the saved one. */
  private recover(failure: JoinFailure): void {
    this.status.mode = 'recovery';
    Object.assign(this.status.wifi, {
      ...ON_SETUP_NETWORK,
      ssid: this.config.ssid,
      join_failure: failure,
    });
    Object.assign(this.status.metrics, SILENT_METRICS);
  }

  private boards(): BoardCatalogResponse {
    return { boards: [this.builtInBoard] };
  }

  private selectBoard(
    body: v.InferOutput<typeof rules.BoardSettingsRequest>,
  ): JsonBodyType | Response {
    if (body.board_id && body.board_id !== this.builtInBoard.id) {
      return refuse(400, `unknown board descriptor '${body.board_id}'`, 'board_id');
    }
    if (body.descriptor?.id === this.builtInBoard.id) {
      return refuse(
        400,
        `board descriptor id '${body.descriptor.id}' is a built-in; choose a different id for a custom board`,
        'descriptor',
      );
    }
    this.status.board = body.descriptor ?? this.builtInBoard;
    this.forgetProfiles();
    return { ok: true, rebooting: true };
  }

  /**
   * Like the firmware: a catalog for another board is refused, its active
   * profile is ignored, and the one in use stays while the catalog keeps it.
   */
  private replaceProfiles(catalog: AudioProfileCatalog): JsonBodyType | Response {
    if (catalog.board_id !== this.status.board.id) {
      return refuse(400, 'These profiles are for another board.', 'board_id');
    }
    const active = this.profiles.active_profile_id;
    this.profiles = {
      ...catalog,
      active_profile_id: catalog.profiles.some((profile) => profile.id === active) ? active : null,
    };
    return { ok: true };
  }

  private activateProfile(profileId: string | null): JsonBodyType | Response {
    if (profileId && !this.profiles.profiles.some((profile) => profile.id === profileId)) {
      return refuse(400, 'No profile has that id.', 'profile_id');
    }
    this.profiles.active_profile_id = profileId;
    const profile = this.profiles.profiles.find((entry) => entry.id === profileId);
    if (profile) Object.assign(this.status.audio, profile.audio);
    return this.levelsApplied();
  }

  /**
   * Like the firmware: a running codec takes new levels at once, the setup
   * network keeps them for commissioning, and any other device restarts.
   */
  private levelsApplied(): JsonBodyType {
    const codecRuns =
      this.status.mode === 'provisioned' && this.status.health.status !== 'blocking';
    return codecRuns || this.status.mode === 'setup' ? { ok: true } : { ok: true, rebooting: true };
  }

  /**
   * One read of the device log. The device keeps logging between reads, so
   * each read adds a line and a follower sees the log move.
   */
  private nextLog(): LogsResponse {
    this.log.append(
      this.status.metrics.playing
        ? `stream: sent ${this.status.metrics.packets_total} packets`
        : 'capture: input silent, stream paused',
    );
    return this.log.read();
  }

  private metricsText(): string {
    const metrics = this.status.metrics;
    return [
      `streamline_stream_packets_total ${metrics.packets_total}`,
      `streamline_stream_bytes_total ${metrics.bytes_total}`,
      `streamline_playing ${metrics.playing ? 1 : 0}`,
      '',
    ].join('\n');
  }
}

/** Bytes that open as an ELF file does, which is what a crash dump is. */
function elfImage(size: number): ArrayBuffer {
  const image = new Uint8Array(size);
  image.set([0x7f, 0x45, 0x4c, 0x46]);
  return image.buffer;
}
