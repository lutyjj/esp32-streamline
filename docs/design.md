# Design Notes

This document records architectural decisions. [Architecture](architecture.md)
maps the current components, runtime flows, state ownership, and build topology.

## Decision

Use a supported ESP32 line-in board as a remote analog-to-network bridge, but
do not make it responsible for the whole media system.

The ESP32 should:

- initialize the audio codec
- capture 16-bit stereo PCM from I2S
- timestamp or sequence packets
- send packets over Wi-Fi to a fixed bridge
- expose simple diagnostics over serial or HTTP

The bridge host should:

- absorb Wi-Fi jitter
- optionally resample
- publish each source to Music Assistant as a Sendspin live input
- publish the stream for Snapcast, Icecast, or any HTTP player
- handle player compatibility and multiroom behavior

## Protocol Choice

The device sends raw PCM with a small fixed header defined in
[pcm-protocol.md](pcm-protocol.md). The transport is a persistent TCP
connection (Rust `std::net` over lwIP). TCP
gives ordered, recoverable delivery, and the split capture/network task design
keeps a network stall from blocking I2S capture.
[tcp-transport.md](tcp-transport.md) states the runtime contract.

At 48 kHz stereo 16-bit, the raw payload bitrate is about 1.536 Mbit/s before
header/TCP/IP/Wi-Fi overhead. That is comfortable for a local Wi-Fi network
and much simpler than encoding on the ESP32.

### Encrypted PCM transport

Encrypted PCM uses TLS 1.3 external PSK with ephemeral ECDHE (`psk_dhe_ke`) and
`TLS_AES_128_GCM_SHA256`. Each device has an independent random 256-bit PSK and
a versioned non-secret identity. ECDHE provides forward secrecy: learning a
device PSK does not decrypt recorded sessions.

TLS terminates in the firmware TCP adapter and at the bridge socket edge.
Capture, ELI1 framing, retry policy, playout, and fanout stay host-testable and
transport-independent. [TCP transport](tcp-transport.md) owns the exact
session, key lifecycle, migration, and recovery contract. The
[machine-readable contract](pcm-transport.json) mechanically checks shared
Rust and Python constants.

#### Evidence

The selection covers cleartext, Noise, custom AEAD records, certificate TLS,
TLS 1.2 PSK, TLS 1.3 PSK, VPN encapsulation, DTLS, and QUIC.

| Candidate | Source authentication | Forward secrecy | Fit |
|---|---|---|---|
| Cleartext TCP | No | No | Compatibility mode only |
| Noise NNpsk0 | Yes | Yes | ESP32 CPU/stack cost and immature Python packages |
| Custom AEAD records | Depends on design | Depends on design | Duplicates protocol, replay, and key-schedule work |
| Certificate TLS | Yes | Yes | Adds issuance, naming, and renewal to single-owner setup |
| TLS 1.2 pure PSK | Yes | No | Lower handshake cost, but recorded sessions depend on PSK secrecy |
| TLS 1.3 external PSK + ECDHE | Yes | Yes | Selected; native maintained boundaries and no certificate authority |
| VPN | Depends on deployment | Depends on deployment | Makes device security depend on external infrastructure |
| DTLS or QUIC | Yes | Yes | Replaces the proven ordered stream without a product need |

[ESP-TLS](https://docs.espressif.com/projects/esp-idf/en/v6.1/esp32/api-reference/protocols/esp_tls.html)
and [Python/OpenSSL](https://docs.python.org/3/library/ssl.html#ssl.SSLContext.set_psk_server_callback)
provide the selected client and server boundaries. The firmware enables only
TLS 1.3 PSK with ephemeral key exchange. The bridge requires the exact TLS
version and cipher before it creates a source.

Measured against the Python 3.14 bridge, the supported ESP32 negotiates the
exact profile with a 736.8 ms device handshake. The session consumes 36,476
bytes of device heap, keeps at least 75,300 bytes free, and streams more than
140 MB of 48 kHz stereo PCM for over ten uninterrupted minutes with zero network
errors.
Wrong keys and unknown identities fail before source admission.

## Server Integration Options

### Music Assistant

The primary path. The bridge publishes every source to Music Assistant's
Sendspin server, where it becomes a Live Input that plays on any Music
Assistant player, stereo pair, or group. Music Assistant can start the input
when a record starts, because the device signal gate drives the Sendspin
source signal. The [bridge reference](bridge.md#music-assistant-live-inputs)
owns pairing and the runtime contract.

A Music Assistant without Sendspin can still play the bridge's
`/streamline.wav` URL as a radio stream. The Home Assistant app is the
simplest way to run the bridge.

### Snapcast

Best when synchronized multiroom playback matters. Convert the PCM stream into a
local FIFO or TCP stream, then point Snapserver at it.

### Icecast / Liquidsoap

Best when a client needs an encoded stream instead of live WAV. Put Liquidsoap
after the bridge to encode FLAC/Opus/MP3 and publish an HTTP stream.

### Sendspin

The bridge, not the device, speaks Sendspin. Sendspin's `source@v1` role
carries captured audio into Music Assistant, and the bridge implements it with
[aiosendspin](https://github.com/Sendspin/aiosendspin), one client per source.

| Placement | Fit |
|---|---|
| Bridge publishes over Sendspin | Selected; the device and the ELI1 transport stay unchanged, and HTTP WAV, recordings, and concealment keep working |
| Firmware publishes over Sendspin | Rejected; it needs WebSocket, Noise, CPace pairing, clock sync, and pairing storage in a nearly full OTA image, and a 500 ms capture backlog that a board without PSRAM cannot buffer |
| HTTP WAV radio URL only | Kept for players outside Music Assistant; it cannot start playback on a signal or appear as a Live Input |

The client dials the configured server instead of waiting for discovery, so a
container needs no multicast. Pairing uses Sendspin's pairing-token method,
because a headless bridge can return a token from an authenticated API call
but cannot show or speak a code. The bridge timestamps each packet at its
capture time, derived from its sequence number, so Wi-Fi stalls reach Music
Assistant as late packets with correct times instead of compressed bursts.
aiosendspin drops capture older than 500 ms, which bounds the stall this path
can absorb below the HTTP playout buffer's.

aiosendspin's `SendspinClient` exposes neither its admitted connection nor
whether the server activated the source role. The publisher reads the
admitted connection through the private `_admitted_connection` in
`sendspin/publisher.py`, and reads role state through the connection's
`_is_role_active("source")` and stream state through its public
`is_source_stream_active()`. Signal reporting goes through the public
`SendspinClient.set_source_signal()`. A public client method for each
private read replaces it when aiosendspin provides one; check both on
every aiosendspin upgrade.

## HTTP WAV Bridge

`bridge` is the deployable HTTP WAV bridge:

```text
ESP32 TCP PCM -> bridge -> http://host:8088/streamline.wav
```

It exposes:

```text
/streamline.wav              live HTTP WAV stream
/streamline.wav?source=<source>  live HTTP WAV stream from one IPv4 or TLS key source
/status                      per-source JSON bridge stats
/health                      PCM listener readiness
```

Run it:

```sh
nix run .#bridge
```

Home Assistant OS can run the same bridge as the Home Assistant app in
`ha-app/`. The app exposes TCP `39000` for
cleartext or authenticated TLS 1.3 PCM and HTTP `8088` for `/streamline.wav`,
`/api/status`, and `/api/health`.

Set each ESP32 target to the bridge host and port `39000`; the bridge and device
select cleartext or TLS for that same destination. Point an HTTP player at
`http://<bridge-host>:8088/streamline.wav`, or
`http://<bridge-host>:8088/streamline.wav?source=<source-id>` to pick one of
several sources. A connected device with streaming enabled provides a playable
stream during quiet input; see the [silence contract](pcm-protocol.md#receiver-playout).
To serve a client that needs an encoded stream, put Liquidsoap/Icecast after the bridge to
publish FLAC/MP3/Opus.

### Bridge discovery

The bridge advertises its PCM listener with DNS-SD over mDNS so a device can
offer it during setup. [`bridge-discovery.json`](bridge-discovery.json) owns
the record values, and the [bridge reference](bridge.md#discovery) describes
them.

| Choice | Reason |
|---|---|
| python-zeroconf advertises | Home Assistant's mDNS engine; aiosendspin already depends on it, so the bridge gains no new package |
| One advertised address: `tcp_bind`, or the default route's | Matches aiosendspin's Sendspin server and sends only an address valid on the interface it leaves from (RFC 6762 section 6.2) |
| TXT carries `txtvers` and `http_port` only | RFC 6763 section 6.7 asks for the version tag; the listener mode stays out because it changes at runtime |
| The device browses on request, not in the background | One ESP-IDF query of up to three seconds per request, reused for two seconds after it ends, keeps boot, capture, and the setup network free of multicast work |
| The console fills the target with the advertised IPv4 address | The device then dials an address, not a `.local` name it must resolve at every reconnect; a moved bridge needs a new search or a typed address |
| The firmware reads ESP-IDF's raw results | esp-idf-svc 0.53's `EspMdns::query_ptr` panics on a name or TXT value that is not UTF-8, and any network host chooses those bytes |
| The Home Assistant app uses host networking | Multicast does not leave Supervisor's private app network. Host networking costs one point of the app security rating and Home Assistant's app guidance advises against it; the ESPHome and Matter Server apps accept the same trade for mDNS. The bridge binds the same two ports either way |

## Board support

StreamLine targets ESP32 boards that can feed 48 kHz stereo PCM into I2S.
The application treats board facts as data: a board descriptor names the
descriptor id, display name, codec driver id, codec address, ESP32 audio pin
map, input labels, audio limits, and an optional local analog output. Settings
validation, `/api/status`, audio hardware initialization, and console controls
read that descriptor.

Board support has three tiers:

- **Official presets** are JSON descriptors in
  `crates/streamline-core/boards/`, compiled into the firmware catalog, and
  tested on real hardware. The device stores the selected descriptor id in
  NVS, resolves it at boot, and reboots after a preset change because pins and
  codec selection are boot-time hardware wiring. A preset name is concrete:
  vendor, board family or revision, and codec variant when that affects
  behavior.
- **Custom descriptors** use the same JSON contract as official presets, which
  is also the `board` that `/api/status` reports. Every field is required, except
  `analog_passthrough` on a board without that output. A
  user-supplied descriptor is sent to `/api/settings/board`, stored in NVS,
  resolved at boot, and accepted only when its compiled codec driver supports
  its I2C address, input lines, gain range, and attenuation range. The
  descriptor shares the configuration snapshot's storage budget, so this path is
  for one selected board definition rather than a downloaded board library.
- **Custom firmware** covers boards that need a new codec driver, different
  clocking, or hardware behavior outside the descriptor contract. The hardware
  layer changes there; capture, transport, settings, and the console stay on
  the descriptor and API contracts.

The hardware adapter converts validated descriptor GPIO numbers into erased
ESP-IDF HAL pins; the capture and codec adapters receive those pins without
naming a board.

The release firmware is a generic ESP32 app image plus an embedded official
descriptor catalog. Per-board binaries are useful when a build needs a
different compiled driver set, a smaller catalog, or hardware behavior that is
not expressible as descriptor data.

## Codec

The resolved board descriptor names the codec driver and the 7-bit I2C address.
The Ai-Thinker ESP32 Audio Kit v2.2 ES8388 preset descriptor uses these I2C
control pins:

```text
SDA GPIO33
SCL GPIO32
```

The known ESP32-A1S codec addresses are:

```text
0x10 -> ES8388
0x1A -> AC101
```

Each board descriptor has a stable id, a display name, a codec driver id with
its I2C address, an ESP32 audio pin map, and the user-facing audio limits.
Built-in presets and custom board descriptors use the same shape and validation
rules. The firmware resolves the descriptor's codec driver id to a typed driver
in the codec adapter. A new codec chip adds its driver and one resolver entry;
the capture, transport, settings, and HTTP paths keep reading the board
descriptor.

## Capture Bring-Up

The production Rust capture adapter uses:

```text
codec:       board descriptor's codec at its I2C address
I2C:         board descriptor's SDA/SCL pins
I2S:         board descriptor's MCLK/BCLK/LRCLK/DIN pins
sample rate: 48000 Hz
format:      16-bit stereo I2S
input:       board descriptor's line input (NVS configured)
gain:        0-100 (NVS configured)
```

### Local analog output

A board descriptor may advertise one `analog_passthrough` output with a codec
line number and user-facing jack label. Absence means unsupported. Codec
validation accepts the descriptor only when every advertised input and the
output line form a supported hardware route.

The Ai-Thinker ESP32 Audio Kit preset routes the selected `LIN1/RIN1` or
`LIN2/RIN2` pair through the ES8388 analog bypass mixer to `LOUT2/ROUT2`, which
feeds the board's 3.5 mm output. The signal does not pass through the ADC,
ESP32, or DAC. The route uses fixed 0 dB mixer and output settings. The unused
`LOUT1/ROUT1` speaker path and its GPIO-controlled amplifier stay off.

`PUT /api/settings/analog-passthrough` persists the desired On/Off state. The
settings response reports that intent; status reports intent, observed active
state, and an optional codec fault. Enabling is rejected on an unsupported
board. A codec write failure mutes and powers down the output pair, keeps the
desired state available for diagnosis or retry, and reports the route inactive.
The firmware also reconciles a persisted route while opening the recovery AP,
so a Wi-Fi startup fault does not make the local audio path depend on the
network.

The selected input drives both PCM capture and local output. An input change
mutes the output around the route switch. Input gain, ADC attenuation, level
calibration, silence detection, and network faults do not change or disable the
analog path. The console calls this feature **Analog passthrough** and exposes
no firmware volume control; listening volume belongs to connected equipment.

Named audio profiles group the input, gain, and attenuation settings behind a
versioned board-bound model. The device keeps up to eight profiles
in its configuration snapshot and applies a selected profile live. The waveform does not identify the
source. An external selector that knows the source state can call the same
activation API as the console. [Audio profiles](audio-profiles.md) owns the
contract.

## LEDs

A board descriptor advertises the LEDs it wires as `leds`, each with a stable
`id`, a console `label`, a `gpio`, an `active_low` polarity, and a
`default_role`. The user assigns each LED one role, stored per board LED id in
`led_roles` on the runtime configuration:

- **status** renders the device state through one shared pattern: one flash in
  setup, two when ready but idle, steady while streaming, three on a startup
  fault. `crate::indicator` owns the pattern.
- **on** and **off** hold the LED steadily lit or dark.

A LED with no assignment uses its descriptor `default_role`, so a board author
can wire a status light and leave decorative LEDs dark without any user action.
`PUT /api/settings/led` takes an `id` and a `role`; the render task reads the
live configuration, so a change applies without a reboot. `/api/status` reports
each LED under `board.leds`, the effective role under `led_roles`, and
whether any LED currently renders status under `indicator.available`.

The role set is forward-looking: a new signal such as an available update adds
one role variant and one render rule, not a matrix of every signal against every
LED. The official ES8388 preset wires one status light on GPIO22; a custom
descriptor can declare up to eight LEDs.

## Buttons

A board descriptor advertises the buttons it wires as `buttons`, each with a
stable `id`, a console `label`, a `gpio`, an `active_low` polarity, and a
`default_action`. The user assigns each button one press action, stored per
board button id in `button_actions` on the runtime configuration. Every
action is the press-driven twin of an API capability, so a button can never do
what a client cannot:

- **toggle_stream** pauses or resumes streaming to the bridge, the same flip
  as `PUT /api/stream`. Capture and the level meters keep running; paused
  packets consume sequence numbers so the bridge sees an honest timeline gap.
  `/api/status` reports this runtime state under `stream.enabled`. A reboot
  resumes streaming.
- **cycle_input** selects the next advertised input line through the same flow
  as `PUT /api/settings/audio`, returning to custom settings.
- **gain_up** and **gain_down** walk the input gain across the board's
  advertised range in eight steps. The official codec's nine-notch 3 dB
  PGA map advances one notch per press. **attenuation_up** and **attenuation_down**
  step the ADC attenuation 3 dB per press; more attenuation is quieter. All
  four clamp at the range ends, write nothing when already at a limit, and go
  through the same `PUT /api/settings/audio` flow.
- **restart** and **factory_reset** mirror `POST /api/restart` and
  `POST /api/factory-reset`. Assigning factory reset gives an unreachable
  device a physical path to setup. It cannot be a descriptor default because
  a simple press has no confirmation step.
- **none** ignores the press.

A button with no assignment fires its descriptor `default_action`.
`PUT /api/settings/button` takes an `id` and an `action`; a press reads
the live configuration, so a change applies without a reboot. `/api/status`
reports each button under `board.buttons` and the effective action under
`button_actions` in `/api/settings`.

An edge detector debounces every button, fires once per released-to-pressed
transition and stays silent about the boot-time level. A press waits while an
API request runs; more presses of that button in the meantime count as one. A button held at power-on or a line pinned at a constant
level never fires. Internal pull resistors are enabled where the pin has
them; input-only pins (GPIO 34–39) rely on the board's own resistor.

The official ES8388 preset maps its six keys: KEY1 (GPIO36) toggles streaming,
KEY2 (GPIO13) cycles the input line, KEY6 (GPIO5) restarts, and KEY3–KEY5 stay
unassigned. A custom descriptor can declare up to eight buttons on any
input-capable GPIO.

The firmware exports read-only runtime state as JSON at `/api/status` and as
Prometheus text at `/api/metrics`. Both endpoints read the same in-memory
identity, network, and streaming counters. Both sample RAM, NVS storage,
uptime, and task count on demand.

## HTTP API Shape

The host-testable Rust `api` module owns endpoint paths, methods, authentication,
request bodies, response bodies, and schema constraints. The ESP-IDF adapter
registers those endpoint declarations and serializes or deserializes their DTOs.
It contains no independent route strings or form-field map.

A host-only `utoipa` feature generates [the OpenAPI 3.1 contract](openapi.json)
from the Rust module. `nix run .#generate` refreshes the checked-in artifact;
`nix flake check` fails when it is stale. The device serves the same artifact at
`GET /api/openapi.json`. The firmware stores this artifact and the embedded
console gzipped and serves both with `Content-Encoding: gzip`, under half their
raw size. Browsers and HTTP client libraries decompress transparently; raw
`curl` needs `--compressed`.

Every build and check of the web pages takes a client Orval generated from the
contracts; `nix run .#generate` writes it to a checkout. Orval generates types,
operation-named Fetch functions, and the Valibot request rules a form checks
before it writes. `web/scripts/contractFacts.ts` adds which writes can
restart the device and which reads need the admin key, and from the bridge
contract which reads need the bridge API token; it fails when a bridge write
is not gated, since the bridge console sends the token with every write. The hand-written
`deviceFetch` adapter owns admin-key injection, error normalization, and the
replaceable transport used by tests. TypeScript rejects an unknown operation,
request field, or response shape. The console's API section gives the address of
the served contract, so a script reads the document the console was built from.

Paths use nouns for state and verbs for actions, and bodies are JSON. `GET` reads state, `PUT`
replaces it, `DELETE` erases it, and `POST` starts an action or creates something. Every write requires
the admin key ([security.md](security.md)). Reads are open where they return
facts chosen for publication; `/api/logs` and the `/api/coredump` reads are the
exceptions, because they return whatever the firmware logged or held in memory
when it crashed. Responses carry
`rebooting: true` when a change restarts the device, so clients react to the
response instead of assuming.

## Console UI

The consoles build on [linen](https://github.com/lutyjj/linen), a component
library written for React, and run it on Preact through `preact/compat`. The
device console is one file the firmware serves from flash, so the build
resolves linen's motion layer to its stand-in, `linen/still`, keeping only
the animations its stylesheet runs, and uses the system fonts rather than
embedding a typeface. Tailwind CSS 4 generates the stylesheet from the
console's and linen's own classes.

| Choice | Reason |
|---|---|
| linen components on `preact/compat` | One design language for both consoles and the WebFlasher, with Preact's runtime size in the OTA image |
| The WebFlasher as a linen page around esp-web-tools' install button | esp-web-tools reads the manifest and owns the port, the erase, the write and the log; the page fills only the button's documented slots, so its install dialog keeps esp-web-tools' own look |
| `motion` resolved to `linen/still` | Every state stays; only movement between states goes, and the bundle drops the animation library |
| System fonts | The embedded typeface was a third of the console's gzipped size |
| linen pinned to a release tarball with its integrity | linen is not on a registry; each console upgrade is a deliberate change to that pin |
| Reads and writes on `@tanstack/preact-query`, beside a hand-written status poll | A read whose connection dropped is read again, and a write's change is read back, with no machinery of the console's own; the poll and the connection story it feeds stay the console's |
| Bridge console requests relative to its own page | A path prefix in front of the bridge, as Home Assistant's ingress puts one, keeps working without the bridge rewriting the page |
| Two request lanes in the transport | The device's server keeps four sockets and closes the least recently used when another arrives; the console holds at most two, status reads in one lane and every other request in the other, so the poll never waits behind the console's own queue |

`nix flake check` fails when the image with the embedded console does not fit its OTA slot.

## QEMU Image Variant

Espressif's QEMU fork emulates the ESP32 but no Wi-Fi PHY, I2S, or codec, so
the production image can boot under emulation only until Wi-Fi bring-up. The
`qemu` cargo feature builds a variant that reaches the network through the
emulated OpenCores Ethernet MAC (`-nic user,model=open_eth`) and skips audio
bring-up. It shares the hardware image's bootloader, partition table, NVS,
board resolution, HTTP API, and embedded console.
The [firmware tests](../CONTRIBUTING.md#firmware-tests) run it.

Two limits bound what emulation can prove. Radio, capture, and codec behavior
exist only on hardware, so a change to them needs a
[hardware proof](../AGENTS.md#hardware-proof). And a
software restart is out of contract under QEMU: the emulated NIC survives a
warm CPU reset that real hardware would clear, and its stale interrupt
crashes the next boot. The tests run QEMU with `-no-reboot` and
treat each boot as one process over the persistent flash file.
