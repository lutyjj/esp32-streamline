# Security Notes

StreamLine is a single-owner appliance for a trusted home LAN. Mutating HTTP
endpoints require a per-device **admin key**, proven by RFC 7616 digest
authentication (SHA-256), so the key itself never crosses the network and a
captured exchange authorizes nothing later. Reads are open except the device
log and crash dumps. Traffic is plain HTTP: request and response bodies are
readable in transit. Keep the device on a trusted segment; do not expose its
HTTP port or setup AP to untrusted networks. An open Wi-Fi network is not a
trusted segment (see [Tracked items](#tracked-items)).

This file is the current security posture: the attack surface, the controls in
place, and the standing items we track or have accepted. The posture matches
or exceeds comparable local-control firmware (Shelly's digest model; ESPHome,
Tasmota, and WLED authenticate with cleartext credentials or a PIN) while
staying cloud-free.

## Attack surface

| Surface | State | Risk |
|---|---|---|
| HTTP writes (`:80`) | Digest-authenticated once provisioned; nonce counts kill replay | No key, no control (config, target, reset); capturing traffic yields nothing that authorizes a later write |
| HTTP reads (`:80`) | Open; never returns secrets | Status and metrics readable, no control |
| Device log (`/api/logs`) | Admin-key gated; open in setup mode, which serves only its own boot's lines | Owner-only; returns the network name, bridge host, and addresses the firmware logged. Never contains keys. See [diagnostics](diagnostics.md). |
| Crash dump (`/api/coredump`, `/api/coredump/image`) | Admin-key gated; open in setup mode, which has no key | A dump copies task memory at a panic and can contain secrets. In setup mode anyone on the setup network can download the stored one. Factory reset erases it, so a dump read there comes from a panic during setup, such as one while a Wi-Fi password was being commissioned, or from a boot whose stored settings the device could no longer read. See [diagnostics](diagnostics.md#crash-dumps). |
| Setup AP | WPA2 with a per-device password minted at first boot; writes open only until an admin key is set | Joining needs the password from the device's serial log, the flasher, or its label. The password is device identity: no reset changes it, no read API returns it, and the factory-reset response is its only API appearance. A button held at power-on starts the AP open for one boot, providing physical recovery from a lost password. |
| OTA update (`/api/ota/update`) | Admin-key gated; vendor RSA-3072 signature verified before commit, plus SHA-256 and auto-rollback | Owner-only; only firmware signed by the trusted key installs |
| Custom-image OTA (`/api/ota/update` with `url`+`sha256`) | Admin-key gated; pinned by the admin SHA-256 and verified against the trusted signing key | Owner-only; a forged image is rejected even when its digest matches, so the URL may be plain HTTP |
| PCM stream (`:39000`) | Explicit cleartext TCP or TLS 1.3 PSK mode | Cleartext permits LAN capture and impersonation; TLS authenticates the source and protects audio |
| Wi-Fi credentials | Plaintext in NVS, write-only via API | Recoverable with physical flash access until factory reset purges them |
| PCM device PSK | Plaintext in NVS, write-only and independently random | Recoverable with physical flash access until factory reset purges it; never returned by a read API |
| Bridge transport state (mode + key map) | Private `0600` atomic file; mutations gated by the bridge API token | Bridge host access exposes enrolled device keys; a token holder can switch the listener mode or replace keys |
| Bridge WAV (`:8088`) | Unauthenticated | Anyone on the LAN can listen |
| Bridge discovery (`/api/bridges`) | Open read; one mDNS browse of up to three seconds, reused for two seconds after it ends | Any LAN host can answer as a bridge, or send eight answers that end the browse before real bridges answer. The device drops an answer naming a second address, lists the rest, and streams only to a target its owner saves. A browse holds the HTTP task, not the control lock. |
| Bridge mDNS advertisement (`5353/udp`) | Announces the PCM port, one IPv4 address, and the HTTP port when HTTP listens on that address | Any LAN host learns where the bridge listens, as a port scan would. Any LAN host can also advertise a bridge under any name, including one that pushes the real bridge's name to a `-2` suffix, so compare the address before saving a target. See [discovery](bridge.md#discovery). |
| Bridge recording API (`:8088`) | Disabled without writable storage; gated by the bridge API token when enabled | Token holder can record, list, download, and delete captures |
| Bridge recording directory | Dedicated writable volume; link-safe file operations and validated metadata | A storage peer can delete or corrupt recordings, but cannot redirect bridge file access outside the directory |
| Bridge Sendspin client (outbound to Music Assistant) | Disabled without a server URL; Noise-encrypted WebSocket; the input stays off until Music Assistant pairs it | A token holder can create a pairing token, and anyone holding that token can pair the source to a Sendspin server and receive its audio when that server requests it |
| Bridge Sendspin state directory | Private directory; identity files `0600` and checked like the transport state; pairing stores `0600` | Bridge host access exposes each source's client identity and pairing secrets |

## Authentication

- Mutating endpoints (`/api/settings/*`, `/api/restart`, `/api/factory-reset`,
  `/api/ota/*`, `/api/transport/*`, `/api/stream`) and the no-op key check
  (`/api/unlock`) require the admin key through **RFC 7616 digest
  authentication**: the device answers an unauthenticated write with a 401
  challenge (`realm="streamline"`, `algorithm=SHA-256`, `qop=auth`), and the
  client proves possession by hashing the key with the challenge nonce, a
  strictly increasing nonce count, and the request's method and URI. The
  device tracks each nonce's count and expires nonces after an hour, so a
  captured exchange cannot be replayed, either byte-identical or redirected at a
  different endpoint. Responses are compared constant-time. Standard clients
  need no custom code: `curl --digest -u "admin:$STREAMLINE_ADMIN_KEY"`,
  Python `requests.auth.HTTPDigestAuth`, and the console's own client all
  speak it.
- Reads are open and never return secrets, with two exceptions behind the
  same digest gate: `/api/logs` returns what the firmware logged, which names
  the joined network and the hosts the device reached, and the
  `/api/coredump` reads return a panic's copy of task memory, which can hold
  anything the firmware held. Setup mode has no key, so it serves both
  without one. No line the log keeps carries a key, password, or PSK, or
  reveals one's length; the setup-network password reaches only the serial
  port.
- Credentials ride in a script-set `Authorization` header, not a cookie, so
  the API is CSRF-safe: a cross-origin request triggers a CORS preflight the
  device never approves, and no browser attaches the digest response
  automatically.
- The key is generated by the browser during commissioning as 24 random bytes
  encoded as hex and stored write-only in NVS. It crosses the wire exactly
  once, over the WPA2-protected setup link; afterwards only digest proofs do.
  An unprovisioned device accepts setup writes until the first key is set;
  after that every write requires it.
- The web UI keeps the key in session storage by default, with explicit opt-in
  browser storage. Unlocking settings lasts 15 minutes. A lost key means
  reflashing to recover. There is no remote reset without the key.

## Control-plane transport

The console and API stay plain HTTP by decision, not omission. A LAN device
cannot serve a certificate a browser trusts: a self-signed certificate warns
on every first visit and trains owners to click through warnings, a
Plex-style public-CA arrangement is a permanent DNS-and-certificate cloud
commitment this cloud-free product refuses, and a local CA is worse UX than
the warning. Every comparable product's local UI (Shelly, ESPHome, Tasmota,
WLED) makes the same call. Digest authentication removes the credential from
the wire; body confidentiality on the home LAN is the accepted residue (see
Tracked items). Terminate TLS at a reverse proxy with a real certificate
before exposing the console beyond the LAN.

## Firmware signing

The device verifies a vendor RSA-3072 signature on every over-the-air image
before it commits, so only firmware signed by the trusted key installs. This
makes the OTA path authenticity-against-forgery, not only
integrity-against-corruption: a swapped release asset, a redirected
custom-install URL, or a man-in-the-middle past TLS is rejected even when its
SHA-256 matches. Release images are signed with the maintainer's key, held only
in a CI secret; local developer builds use a key generated on demand into a gitignored
file, so no signing key lives in the repository. Without hardware Secure Boot
the guarantee covers the network path, not boot-time or physical-flash tampering;
Secure Boot v2 is the roadmap step that closes that gap.
[docs/ota.md](ota.md#firmware-signing) owns the mechanism and the key model.

## PCM transport

TLS 1.3 PSK authenticates encrypted PCM connections. Firmware checks and installs
pause the transport to release its socket and TLS buffers. Release checks retry
a failed fetch once. The [OTA reference](ota.md#update-flow)
owns these resource and retry policies.

Encrypted PCM uses the exact TLS 1.3 profile in the
[transport contract](tcp-transport.md). The PSK authenticates one device; the
ephemeral ECDHE exchange provides forward secrecy. TLS record sequence numbers,
fresh handshake values, and the authenticated transcript reject captured
records or sessions. The bridge disables tickets and early data and admits no
source until the exact TLS version, cipher, identity, and key succeed.

The bridge listener accepts exactly one mode. With TLS enabled it rejects
cleartext before source admission; with TLS disabled it accepts cleartext and
does not negotiate TLS. Secure firmware never retries cleartext. Switching
modes requires a coordinated bridge and device cutover with a short expected
interruption.

Device and bridge key mutations require different credentials (the device's
digest-proven admin key; the bridge's bearer token). The
device generates a PCM PSK from the ESP32 random source and reveals it only in
the stage or recovery response. Device state transitions are failure-atomic.
The bridge bounds its key map and publishes it with durable atomic replacement.
Neither side logs or reads back PSKs.

## Release artifact verification

Every published release asset and container image carries signed provenance
recorded by GitHub attestations, and each release ships an SPDX SBOM
(`streamline-<version>.spdx.json` beside the firmware binaries; image SBOMs
are attached as attestations on the digest of each architecture's image, which the
multi-architecture image refers to). Verify any artifact with
one command:

```sh
# Any release asset: firmware images, ELF, SHA256SUMS, or the SBOM itself
gh attestation verify streamline-<version>-ota.bin --repo lutyjj/esp32-streamline

# Any published container image
gh attestation verify oci://ghcr.io/lutyjj/esp32-streamline-bridge:<version> --repo lutyjj/esp32-streamline
```

Publication verifies every attestation before the release goes public and
fails closed on mismatch. The device's own OTA update keeps its independent
check: it validates the image against the `sha256` the caller supplies from
`SHA256SUMS`.

## Tracked items

| Item | Tracking | Notes |
|---|---|---|
| Cleartext PCM mode | owner-controlled | It provides no confidentiality or source authentication. Use it only when encryption is not enabled or during explicit recovery. |
| HTTP bodies readable in transit on the LAN | by design | Digest keeps the credential off the wire, but request bodies stay cleartext, and an active man-in-the-middle can tamper with a body (`auth-int` is not implemented). The home Wi-Fi password normally crosses only the WPA2-encrypted setup link at commissioning. See [Control-plane transport](#control-plane-transport). |
| Wi-Fi credentials stored plaintext in NVS | by design | Reachable only with physical flash access; out of scope for a LAN line-in streamer. |
| Device on an open Wi-Fi network | owner-controlled | Anyone in radio range joins the device's network as a LAN attacker. They can read HTTP bodies, including the one-time PCM key reveal, and cleartext PCM. They can rewrite the console the device serves over plain HTTP, so opening it on that network in a browser that remembers the admin key, or unlocking it there, hands them the key and every write. An access point copying the network name can capture the device's connection. Digest authentication protects writes only while the owner keeps the key out of any console opened there. The device joins an open network only when a Wi-Fi write sets `open_network`; with a password it joins only WPA2 or stronger, never an open network of the same name. |
| Button-held boot opens the setup AP for one boot | by design | Physical presence substitutes for the password: an attacker in radio range cannot press the button. The window is one boot and closes on restart. |
| Sustained Wi-Fi loss raises the setup AP | by design | Jamming or deauthenticating the home network long enough restarts a provisioned device into recovery, which raises its setup AP and stays there while the denial lasts; alternating denial and release makes it restart repeatedly. The AP keeps its WPA2 password and writes stay behind the admin key, so an attacker gains restarts, not access. [Boot and control flow](architecture.md#boot-and-control-flow) owns the timing. |
| Setup password appears once in the factory-reset response | by design | The response returns the label credential when the owner resets the device for commissioning. No read endpoint returns it, and rotation means a full flash erase. |
| Bridge WAV stream is unauthenticated | by design | Front it with an authenticating reverse proxy before sharing beyond a trusted LAN. |
| Home Assistant recordings are working data, not backup data | by design | [Recording storage](../ha-addon/DOCS.md#recording-storage) covers what happens to them on backup, restore, and uninstall. |

## Bridge

- Keep ports `39000` and `8088` on a trusted network; never expose them
  directly. The Home Assistant app binds the same ports on the Home
  Assistant host's network.
- Set `--source-allow <ESP32 IPv4>` (or `STREAMLINE_SOURCE_ALLOW`) to reject
  unexpected PCM sources. In the Home Assistant app, set `source_allow`.
  This is not a firewall replacement; restrict inbound at the boundary.
- One bridge API token (`STREAMLINE_API_TOKEN`, or the Home Assistant app's `api_token`
  option, at least 16 random characters) gates every bridge mutation: listener
  mode, device-key enrollment, Sendspin pairing tokens, and recordings. The bridge console keeps it in
  browser session storage and sends it as a bearer token; the API never
  returns it. The token rides plain HTTP, so a LAN token holder can switch the
  listener to cleartext or enroll a key. The device never downgrades itself,
  so a forced bridge downgrade stops audio rather than exposing it. Keep the
  token as private as the LAN and rotate it by changing the deployment value.
- Encrypted source identity comes from the authenticated device key id. The
  key status API returns ids, listener state, and counters but never PSKs.
- Sendspin publishing dials only the configured server. The pairing-token
  request requires the bridge API token, replaces the source's pairing
  secret, and is the only response that returns the token; the publishing
  status API never does. The bridge console holds a revealed token in memory
  and drops it when the console locks.
- An authenticated recording request can mint a one-use download ticket that
  expires after 60 seconds. Keep recordings on trusted storage and terminate
  TLS at a reverse proxy before crossing a trust boundary.
- HTTP bodies, connection workers, socket inactivity, producer workers,
  retained sources, client queues, recording queues, recording duration,
  sequence gaps, download tickets, manifest sizes, directory scans, and list
  results all have finite limits. A client that exceeds a connection or socket
  limit is disconnected without allocating another worker. The 4096-byte body
  ceiling counts every received chunk, so a chunked or length-lying request
  meets the same 413 before authentication or parsing. The request-timeout
  option sets a progress deadline for header reads, body reads, and response
  writes, so a stalled client releases its connection slot instead of
  holding it open.
- The bridge console uses a per-response Content Security Policy nonce. It has
  no cross-origin permissions, cookies, third-party scripts, or persistent
  token storage. The bearer header keeps cross-origin form and image requests
  from authorizing an operation.

### Host containment

- The standalone container runs as an unprivileged fixed user. Its supported
  Compose configuration makes the image filesystem read-only, drops every
  Linux capability, sets `no-new-privileges`, and mounts only `/tmp`, the
  bridge's data and the recording volume writable. It shares the host's network so its mDNS
  advertisement reaches the LAN. Sharing the network namespace also lets the
  bridge reach services bound to the host's loopback; `--tcp-bind` and
  `--http-bind` narrow its own listeners.
- The transport state file must be owned by the bridge process user with mode
  `0600`. The bridge validates both properties before parsing enrolled PSKs.
- The Home Assistant app uses Supervisor-owned `/data` for options and
  recordings. It requests host networking so its mDNS advertisement reaches
  the LAN; its listeners then bind on the host's interfaces, and it can reach
  services bound to the host's loopback, such as Home Assistant itself. It maps no
  additional writable host folder and does not request devices, privileged
  mode, the Docker socket, Home Assistant configuration, or the host-wide
  shared and media folders.
- The images hold the bridge, Python and the libraries they need, all pinned by
  `flake.lock`, and no other system. `nix run .#bridge-audit` reports the known
  vulnerabilities of their Python packages, and runs weekly.
- On AppArmor-enabled hosts, Supervisor applies the app's `apparmor.txt`.
  It permits the bundled Python interpreter, runtime libraries, TCP networking,
  UDP for mDNS, name resolution, and writes to application state and scratch storage. It does
  not grant shell execution or Linux capabilities. Shared runtime abstractions
  also permit access to devices such as `/dev/null` and `/dev/urandom`.
  This is filesystem and process confinement, not an outbound network firewall:
  authentication and Supervisor permissions still govern API access.
- The bridge media path does not invoke a shell, start subprocesses, deserialize
  executable objects, load plugins, or fetch user-selected URLs.

### Recording storage

The recording directory is an untrusted persistence boundary. The store pins
an opened directory descriptor for its lifetime and performs later operations
relative to that descriptor. Replacing the configured path cannot redirect an
active bridge process.

The store refuses a symlink as its root. It creates WAV parts and manifest
temporaries exclusively with mode `0600`, does not follow links, refuses
non-regular and multiply linked artifacts, and atomically publishes completed
files. Downloads stream from the verified open file descriptor rather than
checking one path and reopening it. Recovery applies the same rules before it
repairs a part file.

Manifest JSON is data, not authority. The store bounds its size, requires the
exact versioned fields, validates every type and range, derives byte counts and
duration from frames, checks the expected WAV size, and ignores invalid
records. Directory scans and API lists are bounded.

Someone who can write the recording volume can still delete recordings, fill
its space, or make individual artifacts fail validation. Someone who already
controls the container runtime or host is outside this boundary and can control
the bridge process itself.
