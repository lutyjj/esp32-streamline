# Contributing

Contributions are welcome, including AI-assisted ones; the project itself is
built with heavy AI use. [AGENTS.md](AGENTS.md) states the engineering rules,
and [architecture](docs/architecture.md#document-ownership) maps the docs.

## Development

You need [Nix](https://nixos.org/download/) with flakes, and Docker or Podman.
`nix develop` opens a shell with every other tool.

The flake builds the Rust core, which holds the device's logic and runs on any computer,
the firmware around it, the bridge with its container images, and the web pages:

```sh
nix flake check                        # every test, types, clippy, formatting, the contracts
nix fmt                                # format and lint
nix run .#generate                     # rewrite the contracts in docs/ and the pages' API clients
nix run .#bridge                       # run the bridge from source
cargo nextest run                      # only the core's tests
pnpm --dir web test                    # only the pages' unit tests
```

A check also runs alone, such as `nix build .#checks.x86_64-linux.bridge-tests`. The one
that runs the container images, `containers`, starts virtual machines and needs KVM.

The developer tools run in containers: `make tools-check` checks them, and the
[tools guide](tools/README.md) lists their commands.

### Firmware

The firmware builds on Linux. Espressif's toolchain has a development shell of its own,
where Cargo builds in place and compiles only what changed:

```sh
nix develop .#firmware
cd crates/streamline-firmware
cargo build --release                  # add --features test-source for a test tone
cargo run --release                    # also flash the board on USB and show its log
espflash monitor --chip esp32          # only show the log
```

`cargo run` also writes the bootloader and the partition table that updates over the air
depend on, as `espflash.toml` and `.cargo/config.toml` tell espflash. The program it flashes is
not signed, so the board then accepts no update over the air. To install a build over the
air, or to flash a board that keeps updating, [sign it](docs/ota.md#custom-image-installs-development).

To see where the flash goes, `nix run nixpkgs#bloaty -- -d sections,symbols
target/xtensa-esp32-espidf/release/streamline-firmware` lists the largest symbols.

### Serial port

Your user needs the serial device's group, usually `dialout`. The device smoke
(`make tools-smoke-device`) reads the port too, from the default development shell.

espflash selects the port. When exactly one USB serial adapter is
attached and espflash recognizes it (CP210x, CH340) or remembers it, espflash
uses it. Otherwise set `ESPFLASH_PORT`, for example to `/dev/ttyUSB0`; for a single
unrecognized adapter, `cargo run` offers to remember it. A script reads the log for a
fixed time with `timeout 30 espflash monitor --chip esp32 --non-interactive`.

A device on the network needs no serial port to be read: it serves its log at
`GET /api/logs` and its last crash dump at `GET /api/coredump/image`. See
[diagnostics](docs/diagnostics.md).

### Development shell

`flake.lock` pins the shell. To load it on entering the checkout with direnv,
run `echo 'use flake' > .envrc && direnv allow` once; git ignores `.envrc` and
`.direnv/`. The container runtime is the system's: on NixOS, enable
`virtualisation.docker.enable` or `virtualisation.podman.enable`.

### Web pages

`web/` holds the device console, the bridge console and the WebFlasher's page.
A checkout needs `nix run .#generate` and `pnpm install` once, and again when a
contract or `pnpm-lock.yaml` changes.

Working against a real device? Copy [.env.example](.env.example) to `.env`
(gitignored) and set your device's address there. `pnpm dev` in `web/` then
serves the consoles and proxies the API to it.

No device? `pnpm mock` serves the device console against an in-memory fake, and the
bridge console against a real bridge on port 8088, to which a source streams the
firmware's conformance frames: <http://localhost:5173/> is the device console
(`?scenario=first-boot` starts at onboarding), `/bridge.html` the bridge console, and
`/flasher.html` the WebFlasher beside the site's manifest. The fake device unlocks
with 48 `a`s as the admin key, and the bridge with the token
`streamline-demo-bridge-token`.

The journeys in `tests/e2e` run in a browser beside the same backends.
`nix build .#checks.x86_64-linux.web-e2e` runs them all and leaves a screenshot of every
screen in `result`. To run one while you work on it, start Playwright from the
development shell: `nix shell .#demo-bridge --command pnpm --dir web e2e bridge.spec.ts`.

After changing `pnpm-lock.yaml`, for example with `pnpm update`, set the hash in
`nix/pnpm-workspace.nix` as the comment there says. `@playwright/test` stays at the
version of the flake's `playwright-driver`, whose browser it drives.

### CI image cache

GitHub-hosted build jobs use Google's `mirror.gcr.io` cache for Docker Hub
images through the [runner setup action](.github/actions/docker-mirror/action.yml).
The action clears the runner's default Docker Hub login so the public cache
accepts anonymous pulls. Other registry credentials are unaffected.
Docker keeps the image references and digest checks and falls back to Docker Hub
on cache misses. The cache reduces shared-runner pull-limit failures; it does
not guarantee availability for every image. Local Docker configuration is unchanged.

## Pull requests

- Branch from `mainline`; do not push to it directly.
- Use [Conventional Commits](https://www.conventionalcommits.org)
  (`feat:`, `fix:`, `ci:`, `docs:`, `refactor:`, …).
- `nix flake check` must pass, and `make tools-check` after a change to the tools. CI
  runs both.
- Follow the component contract in [AGENTS.md](AGENTS.md). It binds humans
  and AI agents alike.

## Releases

To release, merge the release PR that
[release-please](https://github.com/googleapis/release-please) keeps open on
`mainline`. Publication then runs on its own, as
[build, CI, and release](docs/architecture.md#build-ci-and-release) describes,
and signs the firmware with the `FIRMWARE_SIGNING_KEY` secret
([firmware signing](docs/ota.md#firmware-signing)). If publication is
interrupted, rerun **Actions → Release** with the same tag; every step
converges. Never edit the version files or changelog by hand: land a
Conventional Commit and let the release PR carry it.
[Artifact verification](docs/security.md#release-artifact-verification) shows
how to check what a release published.
