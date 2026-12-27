# Device diagnostics

The device keeps its own log in memory, stores a crash dump in flash when it
panics, and serves both over the API. Reading a node needs no USB cable, no
laptop beside it, and no serial console: anything that can reach the device and
hold the admin key can read logs from this boot and the last, and download
the core dump a panic left behind.

## Read the log

```sh
curl -s --digest -u "admin:$STREAMLINE_ADMIN_KEY" \
  http://192.0.2.10/api/logs
```

```json
{
  "current": {
    "boot": 2751483904,
    "first_sequence": 0,
    "dropped": 0,
    "text": "I (312) wifi: joined, rssi -54\nI (901) httpd: console listening on :80\n"
  },
  "previous": { "boot": 2751483903, "first_sequence": 0, "dropped": 0, "text": "" }
}
```

`current` is the running boot. `previous` is the boot before it, or `null` when
there is none to report. Both carry:

| Field | Meaning |
|---|---|
| `boot` | Identifies the run of the firmware the lines came from. Sequence numbers only mean anything within one boot, so a poller compares this to tell more lines from a restart that began counting again. `/api/status` reports the running boot as `system.boot`, without the admin key, so any client proves a restart by a changed value. |
| `text` | The held lines, oldest first, separated by newlines. A log is text and the device stores it as text, so it is served that way. |
| `first_sequence` | Position of the first line in `text` within the boot, counted from zero; each following line is one higher. A poller names the lines it already read from this. |
| `dropped` | Lines that boot produced and the buffer has already discarded. Non-zero means `text` starts later than the boot did. |

Lines are truncated at 240 bytes and carry no terminal colour codes.

Print one boot's log:

```sh
curl -s --digest -u "admin:$STREAMLINE_ADMIN_KEY" \
  http://192.0.2.10/api/logs | jq -r .current.text
```

The endpoint requires the admin key. Log lines name the network the device
joined, the bridge it talks to, and the addresses it reached, so unlike the
other reads it is not open.

## What reaches the log

Every line the firmware and ESP-IDF write once capture starts: Wi-Fi
association and loss, the codec bring-up, TLS handshake failures, OTA progress
and its verdict, and each warning any component raises, apart from the HTTP
warnings and PCM connection errors below. The capture does not change serial
output: [the serial port](../CONTRIBUTING.md#serial-port) shows the same lines, and the exceptions below
are off at their source, so serial lacks them too.

Wi-Fi disconnects include the SDK reason code and signal level. Connection
failures distinguish association from address acquisition and include the
numeric SDK error. HTTP route-registration messages are suppressed so they
cannot fill the retained log before the console becomes reachable.

Once the device serves its API, a request a client gets wrong adds no line.
ESP-IDF's HTTP request tags (`httpd_uri`, `httpd_parse` and `httpd_txrx`)
report errors only, as in ESP-IDF's captive-portal example, and so does
esp-idf-svc's HTTP server. The warning each such request raises is therefore
not logged: a path not found, a method the path does not serve, an oversized
URI or header, or a connection the client dropped before the response ended.
The client still receives the error status. The device keeps no record of the
request, so a network scanner or a misconfigured poller cannot push the
device's own lines out.

While the setup network runs, a client that joins it sends a steady stream of
DNS lookups and captive-portal probes. The log keeps no line per lookup or
redirect, so that traffic cannot push the setup lines out either; each client
that joins still adds its join lines.

A bridge that stays down or refuses the device adds a line only when the cause
of the failures changes, however long it lasts. The
[PCM sender](tcp-transport.md#runtime-boundaries) logs its first failure, each
change of cause, and the recovery, and ESP-IDF's TLS components log nothing for
the sender's connections.

Allocation failures are recorded with the size requested, the caller, the free
heap, and the largest free block, before any abort that follows them. On a
device that runs out of memory that record is the diagnosis, and it survives
into the next boot.

## What does not

- **The first lines of a boot.** The bootloader and the ESP-IDF startup run
  before the firmware installs its capture, so those reach the UART only.
- **Panic backtraces.** The panic handler writes straight to the UART, below
  the logging library. The log holds what led up to the panic; the dump that
  follows it lands in flash and is served separately; see
  [crash dumps](#crash-dumps).
- **Anything after a power cycle.** Retention across a restart relies on RAM
  the reset does not clear. Pulling power clears it, so `previous` is `null`
  after one.
- **The setup-network password.** Setup mode prints it for serial readers
  such as `espflash monitor` and the WebFlasher, on a line the log never
  keeps, so a log read cannot reveal it.
- **The boot before setup mode.** An unconfigured device serves its log
  without a key, and the boot before it may have run configured, as one does
  before a factory reset. Setup mode erases those lines, so `previous` is
  `null`.

## Sizes

`GET /api/status` reports byte-addressable internal RAM under `system.heap`.
The largest free block limits a single allocation; total free bytes alone do
not show fragmentation. Instruction-only RAM is excluded because audio,
network, and HTTP buffers cannot use it.

`minimum_free_bytes` sums each heap region's lowest free space since boot.
Regions can reach their minima at different times, so this value can be lower
than any observed total. Use current `free_bytes`, `largest_free_block_bytes`
and allocation-failure logs to assess memory pressure during an operation.

The running boot keeps 4 KB of lines, the previous boot 2 KB, both in the
ESP32's RTC slow memory. These fixed buffers need no PSRAM and leave ordinary
internal RAM available for audio and networking. When a buffer fills, the
oldest whole lines are discarded and counted in `dropped`.

Read often enough and the reader keeps more history than the device does: the
console merges each read into what it already holds, so lines that scrolled out
of the device's buffer between two reads stay on screen.

## Network captures

Capture the PCM connection at the bridge's network interface to distinguish
sender gaps, TCP loss recovery, and receiver backpressure. Start before the
connection opens so Wireshark sees the negotiated TCP window scale. On a Linux
bridge host with `tcpdump`, select its receiving interface and device address:

```sh
timeout 90 tcpdump -i eth0 -s 128 -w stream.pcap \
  'host 192.0.2.10 and tcp port 39000'
```

Copy the capture to the development machine and run:

```sh
nix shell nixpkgs#wireshark-cli --command tshark -n -r stream.pcap -q -z conv,tcp \
  -z 'io,stat,1,tcp.len>0,tcp.analysis.retransmission,tcp.analysis.duplicate_ack,tcp.analysis.zero_window'
```

TShark, Wireshark's command-line analyzer, reports TCP
conversations and one-second counts of data segments, retransmissions,
duplicate acknowledgments, and zero-window announcements. TCP headers remain
visible with encrypted PCM; decryption keys are unnecessary.

Compare the same interval with device send-stall, queue-drop, and
heap counters, plus the bridge's loss and underrun counters. Retransmissions
show TCP recovery; zero windows show receiver backpressure. Gaps alone do not
identify their cause. Check capture drops before attributing missing packets
to the connection. Captures contain network addresses and stay local.
For silence-gated sources, interpret the
[playout counters](pcm-protocol.md#receiver-playout) alongside `playing` state.

## Crash dumps

A panic writes an ELF core dump to the dedicated `coredump` flash partition,
where it survives reboots and rollbacks, which touch only the app slots. The dump is a copy of task memory at the moment of the crash, so like
the log it sits behind the admin key. Setup mode has no key and serves a stored
dump to anyone on its setup network; see [security](security.md#attack-surface).
The API verifies the stored checksum before reporting or serving a dump.
Verification runs on request, after the scheduler has started.

```sh
curl -s --digest -u "admin:$STREAMLINE_ADMIN_KEY" \
  http://192.0.2.10/api/coredump
```

```json
{ "present": true, "size_bytes": 23972 }
```

Download the dump and read it with ESP-IDF's `espcoredump.py`, using the
`.elf` published beside the release the device was running:

```sh
curl -s --digest -u "admin:$STREAMLINE_ADMIN_KEY" \
  -o crash.bin http://192.0.2.10/api/coredump/image
espcoredump.py info_corefile -t raw -c crash.bin streamline-X.Y.Z.elf
```

Firmware verifies only the checksum its own ESP-IDF line writes: SHA-256 on
ESP-IDF 6 and CRC32 on ESP-IDF 5. After an update or rollback between the two
lines, a stored dump reads as `"present": false` and the API cannot serve it.
Read it over USB from the `coredump` partition instead, then analyze it as
above:

```sh
esptool.py -p /dev/ttyUSB0 read_flash 0x12000 0xE000 crash.bin
```

`POST /api/coredump/erase` clears the stored dump; an empty partition also
succeeds. Factory reset clears it too. The device keeps one dump: a later panic
overwrites an earlier one.

A missing `coredump` partition makes these endpoints return `503`.

## In the console

**Maintenance → Diagnostics** shows the device log of this boot and the one
before, with a **Follow** switch that reads it again every few seconds, and
copies or saves it. It also downloads and erases the stored crash dump. Both
need the admin key, for the same reason their endpoints do.

## When serial is still the answer

Reach for [the serial port](../CONTRIBUTING.md#serial-port) when the device
does not reach the network at all or when the earliest boot lines matter.
Everything else is readable over the API.

## Streaming counters

Device `/api/status` and `/api/metrics` distinguish where streaming was interrupted.
Each interval represents 256 stereo frames at 48 kHz.

| Status counter | Meaning |
|---|---|
| `capture_lost_packets_total` | Missing capture intervals estimated from elapsed time beyond DMA retention |
| `queue_drops_total` | Captured intervals discarded when the sender queue fills |
| `silence_packets_total` | Intentional silence records offered to the sender queue |
| `send_failed_packets_total` | Records in failed send batches; the peer may have received part of a batch |
| `network_errors_total` | Failed send events, not a packet count |

Do not add send errors to packet counts or assume that a short read means lost
audio: the capture engine assembles short reads into complete intervals.
The [bridge quality window](pcm-protocol.md#quality-measurements) measures
playout gaps separately from capture and transport diagnostics.
