# Architecture

StreamLine captures analog audio on an ESP32 and publishes it through a self-hosted bridge, as a live HTTP WAV stream and as a Music Assistant live input. The device owns capture, local configuration, and transport. The bridge owns network jitter handling, client delivery, Music Assistant publishing, and optional lossless recordings. Playback, media-library management, and multiroom synchronization stay outside StreamLine.

This document maps component ownership and cross-component contracts. The linked references own protocol details, operations, security, and user behavior.

## System map

```mermaid
flowchart LR
  input["Analog source"] --> codec["Board codec"]
  codec --> capture["Firmware capture and signal gate"]
  capture --> tcp["ELI1 over cleartext or TLS 1.3 TCP"]
  tcp --> auth["Bridge transport authentication"]
  auth --> bridge["Source registry and playout buffer"]
  bridge --> wav["HTTP WAV clients"]
  bridge --> recording["Optional lossless recording store"]
  bridge --> sendspin["Sendspin source client per source"]
  sendspin --> ma["Music Assistant live input"]

  browser["Device console"] --> api["Device HTTP API"]
  api --> config["Validated device model"]
  config --> nvs["NVS"]
  config --> capture

  release["GitHub release"] --> ota["Verified OTA installer"]
  ota --> config
```

The PCM path is one-way. The control path is API-first: the embedded console calls the same HTTP operations available to scripts and future clients.

## Components

| Component | Owns | Does not own |
|---|---|---|
| `crates` | Board selection, codec and I2S capture, signal gating, device configuration, telemetry, HTTP API, TCP sender, OTA | Jitter buffering, audio encoding, playback |
| `web` | Device and bridge consoles, the WebFlasher page and its installer manifest, the icon, browser-held credential custody, generated API clients | Device or bridge facts, validation authority, persistent runtime state |
| `bridge` | PCM producer admission, per-source playout, loss concealment, HTTP WAV delivery, Sendspin publishing to Music Assistant, optional lossless recordings, bridge status | Device configuration, source detection, playback, multiroom sync, media-library management |
| `ha-addon` | Home Assistant Supervisor metadata and options, the app's documentation and AppArmor profile | Bridge runtime behavior |
| `tools` | Developer-only capture analysis, bounded serial capture, the Home Assistant app's icon renders, and the boot/API smoke harness for QEMU-emulated and USB-connected devices | Product runtime behavior |
| `flake.nix`, `nix` | The builds and checks of the Rust core, the bridge, its container images and the web pages, the generated contracts and API clients, formatting, the development shell | The device image, component behavior |
| `.github`, Makefiles | Change selection, the firmware, tools and repository checks, release assembly, publishing | Component behavior |

The flake builds the Rust core, the bridge and the web pages. The firmware and the
tools build from public base images and own their dependency and tool configuration.
The firmware embeds the device console that `nix build .#web` makes, and the bridge
package holds the bridge console. Two container images hold that package: the
standalone bridge, and the Home Assistant app, which starts the bridge with the
Supervisor's options.

Dependabot groups updates by the proof they need. Every new component or
dependency surface joins the matching group in `.github/dependabot.yml` in the
same change:

| Group | Cadence | Carries | Proof |
|---|---|---|---|
| `host` | Weekly | The Nix flake's inputs, which carry the bridge's Python and its packages, the tools' uv lockfile, and every Dockerfile outside the firmware | CI without a device; only the advisory QEMU smoke exercises the tools image's QEMU runner |
| `firmware` | Monthly | Cargo and the firmware image | The QEMU smoke, plus a device for network, TLS, or audio changes |
| `github-actions` | Weekly | Workflow and composite action pins | CI itself, so these stay apart from the updates CI judges |

The grouping couples updates in two ways. The repository check audits every
lockfile osv-scanner reads. It cannot read `flake.lock`, so a weekly job audits the
Python packages of the bridge with `nix run .#bridge-audit`. An open advisory in an audited lockfile fails every pull request
that touches a path the `repository` filter in `.github/ci-paths.yml` owns,
such as a lockfile, a Markdown file, or `.github/`. When advisories are open in
two lockfiles, each fix fails on the other: fix both in one pull request, or
accept one in `osv-scanner.toml` with a reason and an expiry. And an update
that needs code changes holds the rest of its group until someone fixes it on
the update branch.

Dependabot leaves the web pages' packages alone, because it cannot write the hash
that Nix fetches them by. They are [updated by hand](../CONTRIBUTING.md#web-pages),
and the repository check reports their advisories. `@playwright/test` follows the
flake's `playwright-driver`, so an update of the flake's inputs can need both to
move; `nix flake check` fails while they differ.

Dependabot reads image pins only from Dockerfiles, so an image a Makefile runs
takes its pin from a Dockerfile stage, as `.github/tool-images.Dockerfile`
does for the repository checks.

The firmware Dockerfile pins the official ESP-IDF source and provides it through
`IDF_PATH`. Cargo pins the Rust bindings for that SDK. Validate these pins
together with the firmware build and QEMU smoke; network, TLS, and audio
changes also need the hardware proof in `AGENTS.md`.

## Firmware boundaries

Two crates separate portable application logic from ESP-IDF:

- `streamline-core` defines validated models and policies. It compiles and tests on the host.
- `streamline-firmware` is the device program. Its modules are thin adapters that own ESP-IDF, hardware, sockets, flash, NVS, and device HTTP bindings. `runtime.rs` wires the capture and network tasks. `main.rs` is the composition root: it selects setup, recovery, or provisioned mode once at boot and gives each adapter its dependencies.

The core may define narrow traits that adapters implement, and it does not depend on ESP-IDF. Hardware observations enter the core as data, and core decisions return as typed values.

### Boot and control flow

1. The firmware opens NVS and resolves a built-in or custom board descriptor.
2. It loads configuration validated against that descriptor.
3. The HTTP listener, its callback registry, and every route initialize before any network interface starts accepting connections. ESP-IDF's route table is not safe to extend while the server matches requests.
4. A configured device attempts station Wi-Fi. Without valid configuration it starts the setup AP. A configured device that cannot reach Wi-Fi starts the setup AP beside a station that keeps retrying the saved network, so it rejoins on its own once the network returns.
5. In provisioned mode, the firmware starts audio capture even when no bridge target exists. It starts the TCP sender only when a target exists. Each connection attempt resolves that target again, so DNS failure or an address change can recover without a reboot. A lost station connection triggers periodic association retries while audio keeps running. After 90 seconds without the link, the device restarts, and step 4 opens the setup AP while the network stays absent.
6. Startup publishes the device state to the HTTP routes; a request that arrives earlier waits for it. An empty admin key permits first commissioning; a stored key gates every write. Provisioned firmware is confirmed only after management probes succeed; in setup mode, an accepted Wi-Fi write confirms it before its reboot.
7. Startup health records whether audio initialized and whether a bridge target exists. It does not control OTA rollback.

Management startup reserves one restart worker before it publishes the device state to the routes.
A successful rebooting mutation signals that worker before sending its response;
a disconnected client cannot cancel the reboot. Further HTTP and button writes
are refused until restart. In setup mode, the board and the saved profiles
persist at once. Every other setting stays in memory until commissioning
persists it, so a write that a boot applies, such
as the stream target or audio levels, answers without restarting. Any restart
before commissioning, including the one a board selection needs to load its
descriptor, discards those values. Configuration validates the station driver's SSID
and WPA2 password limits before committing Wi-Fi settings. An empty password
saves an open network, which a Wi-Fi write chooses only through `open_network`.
The station then joins only an open network by that name; with a password it
joins only WPA2 or stronger networks. The station does not use Enhanced Open
(OWE), so it cannot join an OWE-only network.

The [user journey](user-journey.md) owns the visible behavior of these states. The [security model](security.md) owns who may call each surface.

### Audio flow

The selected board descriptor supplies codec identity, GPIO wiring, input labels, control limits, and an optional local analog output. The codec adapter configures the hardware, and the I2S adapter reads 48 kHz, 16-bit stereo PCM.

On a board that advertises local output, the codec can route the selected input
directly to that output without converting it to PCM. This route is independent
of the I2S capture, signal gate, and network sender. The application core owns
desired, active, and fault state behind a codec-control interface. Portable codec
drivers own register order, muting, settling, and rollback. The hardware adapter
binds their register bus to ESP-IDF I2C with a bounded write timeout.

HTTP and physical-button operations share one control lock across validation,
hardware application, persistence, and publication to readers. Button admission
permits one transient action worker; it releases the slot on spawn failure or
completion. This bounds stack use while preventing stale configuration copies
from overwriting concurrent changes.

For each captured packet, portable code computes levels and updates the signal gate. The firmware sends PCM while the gate reports playback and header-only silence records while idle. Both advance the capture sequence. Pausing streaming (`POST /api/stream` or a button assigned to it) stops both kinds of record. A bounded drop-oldest queue prevents a stalled network from blocking capture. The [PCM protocol](pcm-protocol.md) owns the bytes; the [PCM transport record](tcp-transport.md) owns mode selection, key lifecycle, task placement, timeouts, and reconnect behavior.

### Bridge discovery

`GET /api/bridges` runs one ESP-IDF mDNS browse for the bridge's
[DNS-SD record](bridge.md#discovery). The browse keeps the first eight answers
and ends when the eighth arrives or after three seconds. It holds the HTTP task
for that time but not the control lock, so buttons and the main loop keep
running. A request within two seconds of the last browse's end gets that
browse's bridges, so requests queued behind a browse do not each browse again,
and nothing browses in the background, so discovery never delays boot or
capture.

The adapter copies each answer's raw bytes. The host-tested `bridge_discovery`
module drops goodbyes, unknown TXT versions, malformed names, and answers that
carry anything but one dialable address, keeps one bridge per instance name,
and orders them by name. The endpoint answers `503` on the setup network, where
no bridge can answer, and when mDNS did not start.

### Device API

`crates/streamline-core/src/api.rs` owns device routes, methods, authentication metadata, request and response DTOs, and OpenAPI annotations. The ESP-IDF HTTP adapter registers those declarations and binds them to runtime operations.

`nix run .#generate` writes `docs/openapi.json`. The web pages take their types, client, and request rules from that artifact when they build, so a console never reads the contract from the device. The device serves the same artifact at `GET /api/openapi.json`.

Request schemas carry the device's rules for each field, so a client checks a write before it sends one; rules that join two fields, such as an open network taking no password, stay with the device. JSON Schema counts characters, while the device counts the Wi-Fi name and password in UTF-8 bytes. For those two fields the schema states the character limit the byte limit implies and a pattern that is exact for ASCII, so no keyword refuses a value the device accepts. A refused write answers `400` with `error`, the reason a person reads, and `field`, the request field the device names. `field` is `null` when the device names none, as for a body it cannot decode, which the schema already rules out.

```mermaid
flowchart LR
  rust["Rust API declarations and DTOs"] --> spec["docs/openapi.json"]
  rust --> server["ESP-IDF handler registration"]
  spec --> types["Generated console types and rules"]
  types --> ui["Console API client"]
  spec --> device["GET /api/openapi.json"]
```

## Bridge boundaries

The bridge runs one PCM listener in either cleartext or authenticated TLS mode. A cleartext source is identified by peer IPv4 address. A TLS source is admitted only after the exact TLS 1.3 PSK profile succeeds and is identified by its authenticated device key id; peer IPv4 remains available for allowlist policy and diagnostics. Each source owns an independent playout pipeline. A newer connection for the same source id replaces the older session so packets from a rebooted device cannot mix with stale packets.

The pipeline buffers packets before playout, follows sequence numbers, attenuates repeated audio across short gaps, emits silence for longer gaps, and re-buffers after a sustained outage. Each HTTP client has a bounded output queue; the bridge disconnects a client that cannot keep up. The [PCM protocol](pcm-protocol.md) owns the media and concealment contract.

The optional recording service taps accepted packets before live concealment,
writes received PCM once, and represents missing sequence positions as silence.
It owns a bounded writer queue and a failure-atomic recording store. The bridge
page calls the same authenticated API available to scripts. [Lossless
recordings](recordings.md) owns the user flow, API, storage lifecycle, and
integrity contract.

`bridge/src/streamline_bridge/http.py` owns bridge routes through FastAPI and
their request and response shapes through Pydantic models. `nix run
.#generate` writes `docs/bridge-openapi.json` from that runtime app. The
bridge serves the same contract at `GET /api/openapi.json`, and Orval generates
the bridge console client from the checked artifact. The WAV route uses the
same application but keeps media delivery behind a transport-neutral bounded
client stream.

The optional Sendspin service publishes a source to Music Assistant once a
device has connected under it. It runs its own asyncio event loop on one
thread, because the aiosendspin client is asynchronous while the PCM and
playout paths are threaded. A reconcile pass every half second keeps one
publisher per such source and reports each source's signal; a publisher takes
a Sendspin source lease and a packet tap only while Music Assistant requests
audio. HTTP handlers read the snapshot the loop publishes and submit pairing
requests to the loop. The
[bridge reference](bridge.md#music-assistant-live-inputs) owns the runtime
contract.

The standalone container and Home Assistant app run the same process. `settings.py` reads the environment of one and the Supervisor's options of the other. The [bridge reference](bridge.md) owns the runtime endpoints, lifecycle states, and settings.

## State ownership

| State | Owner | Lifetime |
|---|---|---|
| Wi-Fi, target, transport mode and keys, audio, admin key, board selection, audio profile catalog | Firmware state core and NVS adapter | Across reboots; one commit marker selects complete checksummed snapshots; factory reset commits an empty snapshot without a fallback |
| Stream counters and level state | Firmware runtime | One boot |
| OTA progress | Firmware OTA worker | One boot; the install record behind `ota.last_result` and the diagnostic note persist in NVS until the next install or a factory reset |
| Bridge source pipelines and client queues | Bridge process | One bridge process |
| Active recording sessions | Bridge recording service | Until stop, a resource limit, or bridge shutdown |
| Listener mode and device keys | Bridge transport state file | Across bridge restarts |
| Sendspin client identities and pairings | Bridge Sendspin state directory | Across bridge restarts; one private directory per source id |
| WAV recordings and manifests | Bridge recording store | Until an authenticated delete or external storage management |
| Admin key copy and unlock deadline | Browser session storage, with explicit local-storage opt-in | One tab or browser profile |
| Built console, firmware images, release notes | Build and release automation | Generated artifact; never source state |

Persistent and cross-boundary values enter business logic only after parsing and validation. Secrets never appear in read APIs, build artifacts, logs, issues, or documentation examples.

The complete serialized configuration snapshot is limited to 3,840 UTF-8 bytes,
including JSON escaping, custom board descriptors, and profiles. A save checks
that limit before writing. The 24 KB NVS partition holds two snapshots and the
commit marker as blobs, plus setup credentials, diagnostics, and radio
calibration data. The Wi-Fi driver keeps its configuration in RAM because every
boot applies the saved snapshot. NVS keeps a string within one page but splits
a blob across pages, so a snapshot needs only enough free entries, not one
page's contiguous run, which the other records fragment. Replacement and
garbage collection need spare pages.

The state core writes the inactive snapshot, then atomically replaces a marker
containing its SHA-256 and the previous committed snapshot's SHA-256. A corrupt
active snapshot falls back only to that named, checksum-valid predecessor.
An interrupted write cannot become a fallback. The marker defines ordering,
so no revision counter can wrap. An unreadable marker or two unreadable
snapshots leave the device unconfigured, as does a state key holding another
NVS type; storage I/O errors fail boot.
Factory reset writes an empty snapshot, erases the other one, and only then
moves the marker, with no fallback. An interrupted reset leaves the previous
configuration or none, and corruption cannot restore erased credentials. NVS
marks replaced and erased values without clearing their bytes, so the firmware
purges them after a reset and at every boot; no replaced or erased value stays
readable in flash. Reset also erases the stored crash dump, which can hold the
same credentials. Stored shapes must match the current firmware; no
compatibility reader or migration runs at boot.

## Contract ownership

| Contract | Source of truth | Derived or checked consumers |
|---|---|---|
| Device HTTP API | Rust `api` module | OpenAPI artifact, device registration check, console types |
| Board descriptor | Rust `board` model and descriptor validation | Built-in JSON catalog, NVS custom descriptor, API capabilities, console controls |
| Audio profile catalog | Rust `profiles` model | NVS records, HTTP JSON, generated console shape |
| PCM frame | [PCM protocol](pcm-protocol.md) | Rust encoder and Python parser, checked byte-for-byte against [conformance vectors](pcm-frame-vectors.json) by the flake and the bridge's tests |
| PCM transport constants | [Machine contract](pcm-transport.json) | Rust and Python constants, mechanically checked by both component tests |
| Bridge discovery records | [Machine contract](bridge-discovery.json) | Bridge advertiser and device browser constants, mechanically checked by both component tests; the [bridge reference](bridge.md#discovery) describes the records |
| Bridge device-key map | Bridge transport store | Private versioned file with bounded atomic replacement |
| Release version | [`release-please-config.json`](../release-please-config.json) declares every owner; release-please writes them | `make version-check` requires equality across the version files |
| User-visible stages | [User journey](user-journey.md) | Console and firmware behavior |
| Security posture | [Security notes](security.md) | Device, bridge, Home Assistant app, and deployment guidance |
| Recording timeline and file lifecycle | [Lossless recordings](recordings.md) | Bridge service, HTTP adapter, page, and deployment adapters |
| Sendspin source role | [Sendspin specification](https://github.com/Sendspin/spec) through the pinned aiosendspin release | Bridge publisher, checked against aiosendspin's server in bridge tests |

The PCM frame has two hand-written implementations. Keep changes byte-exact: update the protocol doc, firmware, bridge, and their tests together, then regenerate `pcm-frame-vectors.json` with `nix run .#generate`.

## Deployment shapes

The device always runs the embedded console and API. A bridge runs separately in one of two supported shapes:

- The standalone container shares the host's network. It serves PCM TCP `39000` in one configured mode and HTTP `8088`, and advertises the PCM listener over mDNS.
- The Home Assistant app runs the same bridge package on the host network with Supervisor-owned options, private transport-key storage, and the same ports and advertisement.

HTTP clients read `/streamline.wav`; `/status` exposes per-source bridge state;
`/health` is the bridge readiness probe for its required PCM listener. A deployment with writable
recording storage also serves the authenticated recordings API. A
deployment with a Sendspin server URL dials Music Assistant from the bridge.
Music Assistant, Snapcast, Icecast, editors, and media libraries remain
downstream systems.

## Build, CI, and release

The flake is the command interface of the Rust core, the bridge and the web pages: `nix flake check`, `nix fmt` and `nix run .#generate`. Make is that of the firmware and the tools, which build in containers. Each component Makefile exposes the verbs that apply to it, and the root Makefile forwards `make <component>-<verb>`. Keep build mechanics behind these commands so local runs and CI execute the same ones.

The Check workflow runs `nix flake check` on every change: the tests and clippy of the Rust core, the tests and types of the bridge and the web pages, the pages' journeys in a browser beside a real bridge, formatting, and whether `docs/` holds the contracts the core and the bridge generate. It also runs both container images in virtual machines: the bridge from its Compose file, and the Home Assistant app confined by its AppArmor profile. A second job builds the images, starts the bridge and runs its tests on aarch64. The CI workflow reads component ownership from `.github/ci-paths.yml` and runs each selected `<component>-check` target. The repository check owns Markdown links and style, documentation examples, repository metadata syntax, and release-version consistency. Firmware has a separate job because its ESP-IDF and Cargo caches have different ownership and cost. It also runs for console changes, because the image embeds the console, and it fails when the packaged image exceeds its OTA slot minus a safety margin. The shared `firmware-cache` action owns cache restore, ownership handoff, and reclaim for verification and publishing. CI alone saves cache entries. `CI complete` aggregates change detection, component checks and firmware builds. It does not wait for advisory jobs.

`QEMU device smoke (advisory)` runs automatically for device-contract,
smoke-harness, QEMU helper, tools-image, and firmware changes, using images
built from the tested commit. Its failures remain visible and retain
[failure artifacts](../tools/README.md#debug-a-failed-emulated-run), but do not block merging.
Intermittent emulator crashes and boot failures make this suite unsuitable as
a required check. Host tests do not replace its ESP-IDF, NVS, and OTA
integration coverage; a passing `CI complete` does not prove those paths work.
QEMU image compilation remains required. Reassess the advisory policy when
the [tracked emulator failures](https://github.com/lutyjj/esp32-streamline/issues/430)
are resolved and repeated runs are reliable.

To request the suite regardless of changed paths, run the **CI** workflow
manually with `run_qemu` enabled, or use `make smoke-qemu` to build and test
the images in containers. The QEMU job reports failures without automatic
retries or expected-failure markers.

release-please owns the release lifecycle: `release-please-config.json` declares every version owner and lockfile, a generated release PR carries the version bump and changelog, and merging it creates the tag and a draft GitHub release. Publication verifies that exact commit and that its firmware rebuilds byte-for-byte, pushes write-once versioned images of the bridge and the Home Assistant app for each architecture, joins them into one multi-architecture image each, attaches the Compose file and the firmware artifacts with an SPDX SBOM, and binds provenance attestations to every asset and image digest and SBOM attestations to the firmware and each single-platform image. It verifies those attestations before it publishes the release, and only then moves the `latest` image aliases and the WebFlasher site. The [OTA reference](ota.md) owns image layout and rollback behavior. [CONTRIBUTING](../CONTRIBUTING.md#releases) owns the operator steps.

The Makefiles remain routing and reproducibility boundaries. Keep component logic in language-native code and split reusable GitHub workflow mechanics into actions when more than one workflow owns the same lifecycle.

## Naming

Use these terms across code, APIs, and docs:

| Term | Meaning |
|---|---|
| device | One ESP32 StreamLine appliance |
| board | The physical ESP32 audio board described by a board descriptor |
| source | A bridge-side PCM producer, identified by peer IPv4 in cleartext mode or authenticated device key id in TLS mode |
| bridge | The process that converts PCM packets to HTTP WAV |
| stream target | The bridge host and TCP port configured on a device |
| client | A consumer reading the bridge's HTTP WAV stream |
| audio profile | A named, board-bound set of input controls |

Use `node` only where an external platform defines that term. Use concrete board and codec names only for concrete descriptors or drivers.

## Document ownership

- [README](../README.md) introduces the product, its quick start, and its configuration.
- [CONTRIBUTING](../CONTRIBUTING.md) owns development setup, flashing, and the release procedure.
- This document owns component and dependency boundaries.
- [Design notes](design.md) own architectural decisions and integration choices.
- [Bridge reference](bridge.md) owns bridge endpoints, source lifecycle, and tuning options.
- [Device diagnostics](diagnostics.md) owns the device log, crash dumps, network captures, and streaming counters.
- [Lossless recordings](recordings.md) owns bridge recording behavior, storage, and API semantics.
- [User journey](user-journey.md) owns visible setup, steady-state, and recovery promises.
- [The icon](icon.md) describes the icon's drawing and owns its derived files.
- [PCM protocol](pcm-protocol.md) and [TCP transport](tcp-transport.md) own the audio wire and runtime transport contracts.
- [Audio profiles](audio-profiles.md), [OTA](ota.md), and [security](security.md) own their feature and risk contracts.
- Component READMEs orient contributors to that component and link to the owning references instead of copying them.
