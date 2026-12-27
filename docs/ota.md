# Over-the-air updates

The device installs signed firmware from GitHub releases. Daily automatic
updates are enabled by default. After a ten-minute boot delay, the device checks
on its selected daily or weekly cadence and waits for idle audio before updating.
Maintenance → Updates controls the schedule and offers manual checks and installs.

## Update flow

`POST /api/ota/check` checks for a newer release without writing flash.
`POST /api/ota/update` installs it when the JSON body is `{}`, or a custom image
when the body names its `url`. Both pause audio for the operation, require
digest authentication, and return `202` after reserving their background worker.
An active worker returns
`409`; a worker that cannot start returns `503` and leaves OTA available to retry.
An installed image keeps the worker reserved and reports `ota.busy: true` until
the device reboots.
While `ota.busy` is true, the device refuses any request that can restart it or
select another boot slot before that request changes anything. Restart, factory
reset, rollback, and every other write that may reboot return `409`; the restart
and factory-reset button actions do nothing. The contract marks each such
operation `x-restarting: true`.
An automatic attempt that cannot start retries after one minute, still waiting
for idle audio and respecting the disabled schedule.

1. The worker pauses streaming and waits for the sender to close its PCM
   connection before opening HTTP or HTTPS. This releases the capture queue,
   send batch, socket, and TLS memory;
   meters stay live. A timeout leaves firmware slots intact and resumes audio.
   A device without a sender proceeds immediately.
2. HTTPS needs the time, because mbedTLS checks the dates of the certificates.
   The device keeps its clock at the time of `time.cloudflare.com`. An attempt
   before the first answer since the boot asks again and waits, for up to
   45 seconds. The setup and recovery modes keep no time, so HTTPS fails at once
   there. Plain HTTP skips this step.
3. The worker starts the download of
   `releases/latest/download/streamline-ota.bin` and reads the version in the
   image header, before anything is written to flash. An attempt that fails here
   repeats once after one second, with the failed connection released.
4. A check ends the download, reports `up-to-date` or `update-available` and
   resumes audio. An install goes on only if the release is newer than the
   running firmware.
5. The image streams into the inactive slot. The TLS receive buffer is allocated
   once after the handshake and held until the download finishes, avoiding
   repeated large allocations on a fragmenting heap. A server that sends nothing
   for five seconds ends the install.
6. The image must have a signature of the key that signed the running firmware.
   Only then does the installer select the new boot slot and restart. A failure
   resumes streaming and reports its cause.

`GET /api/status` reports progress under `ota`, and `ota.last_result` says how
the last install ended:

| `last_result` | Meaning |
|---|---|
| `none` | No install has written a slot since the last factory reset. |
| `failed` | An install began downloading into the inactive slot and stopped before the device restarted into it: the download or the image was refused, or the device restarted during the install. A run that stops earlier, such as a failed release check, reports its failure under `phase` and `message` and leaves `last_result` as it was. |
| `installed` | The device runs the image the last install wrote. |
| `rolled-back` | The device runs the other slot: the new image did not start, or a [manual rollback](#manual-rollback) returned to the previous one. |

The device records which slot an install wrote and compares it with the slot it
boots from, so the result holds when the new image has the same version.
`ota.running_slot` names the slot it boots from, such as `ota_0`, so a client
can tell that an install or a rollback booted another image, even one with the
same version.
`GET /api/settings` reports
`auto_update_schedule`; `PUT /api/settings/firmware` sets `disabled`, `daily`,
or `weekly` without a reboot.

## Custom image installs (development)

`POST /api/ota/update` with a `url` installs the image at that
address regardless of version. A custom install uses the same signature
verification as a release install.

1. Build and sign the image with the [key that the device trusts](#signing-keys-and-development-builds):

   ```sh
   nix build .#firmware
   nix run .#sign-firmware -- result crates/streamline-firmware/.dev_signing_key.pem dist
   ```

   This writes `dist/streamline-ota.bin`. In the
   [firmware's development shell](../CONTRIBUTING.md#firmware), `sign-firmware` also takes
   Cargo's `target/xtensa-esp32-espidf/release`.
2. Serve the image on the LAN using an HTTP server.
3. Submit the image URL through the API or Maintenance → Updates → Install a
   custom image.

A plain HTTP URL works on an offline bench because the signature authenticates
the image. Signed query parameters remain in the request; status, logs, and diagnostics identify the source only as
"custom image". URLs with userinfo or fragments are rejected.

### Signing keys and development builds

A device enrolled with a development key installs only what that key signed. Keep the
same key between builds, and disable automatic release updates while the device
trusts it.

To test a revision on a release-key device, dispatch the **Sign** workflow on its
branch:

```sh
gh workflow run sign.yml --ref <branch>
```

The run builds the firmware, signs it with the repository's signing key, and uploads
`signed-firmware-<commit>` as a three-day workflow artifact. Download it with `gh run download <run-id> -n
signed-firmware-<commit>`, then install its OTA image through the custom-image
API. This does not publish a release or change automatic-update assets. Only
maintainers who can dispatch workflows can request this signing operation;
ordinary pull-request runs never use the signing key. Review the selected
revision before dispatching: its image will be trusted by release-key devices.

For unattended transport tests, also set `test_source=true`. This build replaces
captured PCM with a 1 kHz square wave while preserving real I2S read timing,
Wi-Fi, and the selected transport. It reports `firmware_variant: test-source` in
status and the console. The normal image reports `standard` and excludes the
generator. Install the normal image after testing. `nix build .#firmware.test-source`
builds the same variant.

A device accepts only the key in **signature block 0 of its running image**.
ESP-IDF signed-on-update mode compares only block 0 of the incoming image against
that key. Adding a second signature block does not switch the trusted key.

A development-signed device cannot install a release-signed image. A
release-signed device cannot install a development-signed image through the
normal installer. Serial-flashing the destination key's `-full.bin` enrolls
that key. Repeated ordinary OTA attempts cannot change trust: they download
the image and consume the inactive slot before signature verification rejects it.

A maintainer with the current signing key can also authorize a one-time
enrollment firmware. Such an image must pin exactly one destination image's
SHA-256 before opening its download or flash slot, retain admin authentication,
and boot back into signature-enforcing firmware.
This requires a separately reviewed, signed bootstrap build; the normal
firmware exposes no signature-bypass setting. Returning to release trust needs
the same authorization from the development key or a serial flash.

`GET /api/status` reports `ota.signing_key_sha256`, the SHA-256 of the running
image's block-0 public key, or an empty string if it cannot be read. Maintenance →
Updates → Install a custom image shows the same digest. `signed_updates` describes signature
enforcement; it does not identify a release key. Compare the digest with the
signing key used to produce the intended image. A version match alone says
nothing about signing-key compatibility.

## Safety: rollback

The rollback-enabled bootloader starts a newly installed slot in
*pending-verify*. A provisioned device confirms it only after it reaches its
home network, publishes its state to the management routes, and successfully reads
complete responses from `/api/status` and `/api/settings` through the HTTP
server. A device in setup mode confirms when it accepts a Wi-Fi write, unless
an update is in progress: the write proves the management plane, and the
reboot that follows would otherwise roll back an update that left the device
unconfigured.
[Boot and control flow](architecture.md#boot-and-control-flow) owns the
startup order.

HTTP startup, route registration, or probe failure leaves the image unconfirmed.
The firmware records a management startup failure in the persistent OTA note
when storage is available and restarts on a fatal error. A reset before
confirmation lets the bootloader revert to the previous image. Recovery mode
confirms only after the saved network returns and the management probes pass,
before restarting into provisioned mode. That automatic restart waits for any
active OTA operation, including its installed-to-reboot interval. Slot
confirmation and restart reservation share the control lock with OTA admission;
management probes run outside that lock. A recovery probe or confirmation
failure leaves the setup network running for the next retry.

The [firmware tests](../CONTRIBUTING.md#firmware-tests) install a signed `qemu-fail-management` image whose management
probe receives HTTP 404. They verify the automatic restart, return to the
confirmed slot, and persisted failure note. This variant implies `qemu` and is
excluded from hardware builds.

Audio health is outside the confirmation gate. A failed codec stays visible in
the console and cannot cause a firmware rollback.

### Manual rollback

`POST /api/ota/rollback` selects the inactive slot and restarts without a download.
That image boots pending verification and must pass the same management gate.
`ota.rollback_available` and `ota.rollback_version` describe the valid image in
the inactive slot. A device with only one written slot reports it unavailable.

An install consumes the rollback image when it starts writing the inactive slot.
A later download or verification failure leaves the running image intact but may
leave no rollback image. Status reads the slot state afresh to report this.

## Startup health

Startup health describes whether the audio codec initialized and a bridge is
configured. `/api/status` carries the verdict under `health`, including severity,
details, remedies, and whether each condition can be fixed through configuration.
`GET /api/health` returns `200` when nothing blocks and `503` for a blocking fault.

This boot snapshot describes audio usability separately from management
readiness. A codec failure keeps the provisioned device reachable for repair.
See [the user journey](user-journey.md).

## Post-mortem diagnostics

`/api/status` reports persistent `diagnostics.last_ota` and
`diagnostics.last_fallback`, plus this boot's `reset_reason`. The OTA note
explains `ota.last_result` in words and names the firmware version that wrote
it. The console exposes these diagnostics; the
[diagnostics reference](diagnostics.md) covers logs and crash dumps.

## Firmware signing

Firmware enforces RSA-3072 signatures through ESP-IDF signed-app verification
without hardware Secure Boot (`CONFIG_SECURE_SIGNED_ON_UPDATE_NO_SECURE_BOOT`).
It requires ESP32 revision 3.0 or later. No eFuse is burned. Physical serial
flashing can replace the trusted image, so this protects the OTA path rather than
boot-time or physical-flash integrity.

`nix run .#sign-firmware` makes a secure-padded image from a build and appends the signature
with `espsecure`. Release CI gives it `FIRMWARE_SIGNING_KEY`, a secret of the repository,
through a pipe. The private key never enters the build. The images of the firmware tests are
signed with a key that their build makes and throws away.

A development key stays on your computer. Make it once, in the
[firmware's development shell](../CONTRIBUTING.md#firmware) and the root of the repository,
at the path that git ignores:

```sh
espsecure generate-signing-key --version 2 --scheme rsa3072 crates/streamline-firmware/.dev_signing_key.pem
```

To enroll a device with it, sign a build and write the full image over USB:
`espflash write-bin --chip esp32 0x0 dist/streamline-full.bin`. See
[signing-key constraints](#signing-keys-and-development-builds).

## Security

| Control | Effect |
|---|---|
| RSA-3072 signature | Rejects images not signed by the running image's trusted key |
| Digest authentication | Requires the admin key for checks, installs, and rollback |
| HTTPS certificate validation | Authenticates release download servers |
| Bootloader rollback | Reverts an image that resets before management confirmation |

Image authenticity rests on the signing key. An HTTPS connection alone cannot
authorize an image signed by a different key. See the
[security reference](security.md) for the trusted-LAN boundary.

## Partition layout

`crates/streamline-firmware/partitions.csv` owns the layout for 4 MB or larger flash.
Larger devices leave their upper flash unused. The table is applied at serial
flash time, not by OTA.

| Partition | Size | Role |
|---|---|---|
| `nvs` | 24 KB | Device configuration and credentials |
| `otadata` | 8 KB | Boot-slot selection and verification state |
| `phy_init` | 4 KB | RF calibration |
| `coredump` | 56 KB | Persistent crash dump |
| `ota_0`, `ota_1` | 1.9 MB each | Running and inactive application slots |

## Build artifacts

`nix run .#sign-firmware` creates the files of a release. Their names are the same
in every release, because devices find the newest image by its name:

- `streamline-full.bin`: partition table, rollback-enabled bootloader, and
  signed application for serial flashing.
- `streamline-ota.bin`: signed application for OTA.
- `streamline.elf`: the program with its symbols, for [crash dumps](diagnostics.md).

## Migrating existing devices

OTA cannot change the partition table or bootloader. A layout change requires
erasing flash and serial-flashing the full image, then commissioning the device.
