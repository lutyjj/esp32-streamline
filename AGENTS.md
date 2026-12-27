# AGENTS.md

StreamLine makes an ESP32 audio board a network source for Home Assistant and Music
Assistant. [Architecture](docs/architecture.md) explains its parts and names the document
that owns each fact. [CONTRIBUTING.md](CONTRIBUTING.md) has the commands. These rules hold
for people and agents.

## Rules

- **No backward compatibility.** Nothing outside this repository depends on it, no release,
  no flashed device and no stored state. A change moves every caller and deletes the old
  shape. A device that cannot read its stored state is set up again. Only the owner decides
  to support an old shape.
- Prefer the standard library, a maintained dependency or a feature of ESP-IDF to code of
  our own. Accept a workaround only for a fault of ESP-IDF, and say which one it is for.
- Audio must not get worse. Buffer and queue sizes, Wi-Fi options, task priorities and
  codec levels come from measurements. Change one only with a real stream measured before
  and after.
- Decisions live in `streamline-core`, whose tests run on any computer.
  `streamline-firmware` only binds them to ESP-IDF. When the core needs the hardware, it
  owns a small trait that the firmware implements, as `transport::KeyVerifier` shows.
- The web consoles split the same way: behavior in `lib` and `state` with tests, and
  components that only render it.
- Whatever a person can do in a console is an operation of the API first.
- Define a contract once and generate the rest with `nix run .#generate`. Never edit its
  output. The PCM frame is the one exception, with two implementations that
  [conformance vectors](docs/pcm-frame-vectors.json) hold together.
- One concept has one name, in code, API, consoles and documents. Use the name that is
  there, or rename it everywhere.
- Judge a change to a console by the [user journey](docs/user-journey.md): no dead end, and
  no state that a person cannot leave or understand.
- Documents and comments state what is true now, never what changed. Each fact stands once,
  in the document that owns it, and a change corrects every document it makes stale.

## Before a push

- `nix flake check` passes. A flake sees only the files that git tracks, so `git add` new
  ones first.
- A change to a console was looked at on a phone, a foldable folded and open, and a desk.
- A change that the emulator cannot fail has its hardware proof.

### Hardware proof

The [firmware tests](CONTRIBUTING.md#firmware-tests) are enough for the boot, the setup, the
API and its login, the stored state, and updates. Prove these on a device: audio, Wi-Fi and
its fallback, lights and buttons, the stream to a bridge, and everything about memory, TLS
or timing. An update that ran out of memory during its download passed every emulated test.

Install the build [over the network](docs/ota.md#custom-image-installs-development). The
serial port is for a new partition table, a new bootloader and recovery. `.env` holds the
address and the admin key of the device, as [.env.example](.env.example) shows. A restart,
an update and a check for updates interrupt the stream, so look at `metrics.playing` in
`/api/status` first.

## Publishing

- This repository is public. Addresses, host names, network names and keys of a real setup
  stay in `.env`. Examples use `192.0.2.x` and invented names, in commits and issues too.
- Work for the owner goes to `mainline`, one finished change at a time. Everyone else opens
  a pull request.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org), whose types
  decide the releases, and carry no attribution trailers.
- Release Please writes the versions and `ha-addon/CHANGELOG.md`. Never edit them by hand.
