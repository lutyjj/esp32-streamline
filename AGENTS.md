# AGENTS.md

Rules for AI coding agents in this repository. Humans follow them too — see
[CONTRIBUTING.md](CONTRIBUTING.md) for setup and the PR flow.

## Understand before changing

Read [README.md](README.md), [CONTRIBUTING.md](CONTRIBUTING.md), and `docs/` first. Do not re-derive decisions
already documented there.

## Value engineering time

Say what you want to say with the fewest words. Good engineers don't talk
much; they do.

## Write docs people can read

Lead with the point. Use active voice and simple sentences. State every fact
once, in the document that owns it, and link to it from everywhere else.
Assume readers range from firmware engineers to someone flashing their first
board.

## Write for the present, not the past

Document and comment the current state only. Never frame things as history —
no "previously X, now Y", "was/now", "changed from", or changelog narration in
docs or code comments. Write as if the code was always this way. History
lives in git.

## Build for the present, carry no legacy

Prefer a clean break to a compatibility layer: a shim, deprecated alias,
path-preserving re-export, dual-format reader, or version fallback is a second
definition that obscures which shape is current and tends to outlive its
purpose. Change every caller and delete the old shape in one change. The
project has no external users, so nothing creates a compatibility obligation:
not a published release, not a flashed device, not stored state. Delete the
old shape outright; whatever still holds it re-commissions or gets reflashed,
and a device whose stored state no reader accepts is unconfigured. No
dual-format readers, no deprecation aliases, no versioned migrations. Taking
on a real compatibility obligation is the owner's explicit decision once
external users exist, not a default this file grants. This is the code
counterpart to "Write for the present, not the past".

## Keep logic testable; push hardware to the edges

Application logic lives in the `streamline-core` crate and its tests run on the
host. ESP-IDF, the network, and flash live in `streamline-firmware`, whose
`main.rs` is the composition root and whose `runtime.rs` wires device tasks. New
logic goes in the core; adapters stay thin wiring. When the core must reach
hardware, define a small trait it owns and implement that trait in the adapter —
never call a concrete driver from the core. `update::install_verified` and its
adapter in the firmware's `ota.rs` are the pattern to copy.

The console follows the same rule: behavior lives in each console's `lib`
and `state` modules (`web/src/device/` and `web/src/bridge/`, with
what the consoles share in `web/src/shared/`) and is tested with vitest
on the host; components
stay thin renderers over that state. A console behavior change ships with
its test. To exercise a console without hardware, use `make web-dev-mock`
or `make web-e2e`, which run the fake device in `web/src/device/mocks`
beside a real bridge container that `streamline-pcm-source` feeds, instead of
a throwaway harness. Handlers
Orval generates from the contract answer every device operation the fake
keeps no state for, so a new endpoint whose answer depends on state needs a
handler in the fake.

## Write meaningful unit tests

Unit tests are design pressure, not coverage accounting. Test behavior at the
smallest useful unit, with hardware, sockets, clocks, and files replaced by
fakes or narrow interfaces. A useful unit test proves a contract, edge case, or
failure mode that can break independently; it does not just execute lines,
mirror implementation details, or exist to raise a coverage number. If logic
cannot be unit tested without a real device or service, move that logic inward
until it has a testable boundary.

## One module, one job

Each module does its own thing. Transport, parsing, orchestration, and
persistence do not share a file. A reader should learn what a module does
from its name and the first line of its doc comment.

## Simple, with seams

Write the simplest thing that works; do not add abstraction on speculation.
But isolate what changes — URLs, transports, sinks, clocks — behind a narrow
interface so it can be swapped or faked in a test. Abstract when it removes
duplication or unlocks a test, not before.

## Design for the whole journey

The console is one user journey, from first boot to steady streaming.
[docs/user-journey.md](docs/user-journey.md) defines its stages and promises;
judge any UI change against them: no dead ends, no unexplained interruptions,
no state the user cannot leave or understand. A change that fixes one screen
but opens a seam elsewhere in the journey is not done.

## Every capability is an API first

Machines are users too: scripts, tests, AI agents, and future clients (CLI,
MCP) must be able to drive the device end to end without a browser. Anything
a person can do in the console exists first as a clean HTTP endpoint that the
console merely calls. If a change adds behavior only a human clicking a UI
can reach, put the API in first and the UI on top.

## Derive cross-boundary contracts

When components share a wire format or API shape, define it once and derive
every representation that tooling supports. The Rust `api` module generates
`docs/openapi.json`; the firmware adapter uses its routes and DTOs, and the
console generates its client types from the artifact, which also carries the
canonical example device (the `StatusResponse` and `SettingsResponse` schema
examples) that client fixtures derive from instead of hand-writing device
state. Run `nix run .#generate` after a contract change. `docs/pcm-protocol.md` owns the
PCM frame that `streamline-core`'s `protocol.rs` and the bridge's `protocol.py`
implement byte-exactly; its two implementations remain a deliberate exception
until that protocol has generation tooling.

## Components share one build contract

Each component (`bridge/`, `crates/streamline-firmware/`,
`tools/`, `ha-addon/`) owns its Makefile, container image or build target,
dependency pins, and tool config. The Rust pins are the workspace's, in the
root `Cargo.toml` and `Cargo.lock`. Component Makefiles expose the same verbs
where they apply — `format`, `lint`, `test`, `image` — and include
`mk/common.mk` for cross-cutting values. The root `Makefile` is the public
interface: `make <component>-<verb>` forwards to the component, and
`make lint | test | check | format` fan out across all of them. Prefer these
targets over ad-hoc docker invocations. To add a component: give it a
Makefile with the standard verbs, a `<name>-check` aggregate in the root
Makefile, and a filter entry in `.github/ci-paths.yml`.

`crates/streamline-core` and `web/` have no image: the flake builds, formats, lints
and tests them, and generates the contract in `docs/` and the pages' API clients.
Each package and check of the flake is one file in `nix/packages` or `nix/checks`.
`web/Makefile` holds only what runs beside a real bridge.

## Self-contained beats shared

Every component builds standalone: its Dockerfile starts `FROM` a public
image and its pins live in its own files. Accept small pin duplication —
Dependabot refreshes it according to the dependency boundary in
[`docs/architecture.md`](docs/architecture.md#components). Do not introduce
local base images or hidden include chains; a contributor must understand any
one component without tracing build plumbing. Deliberate exceptions own their
wiring locally: the firmware embeds the `device.html` of `nix build .#web`; the
bridge packages its `bridge.html`; and the Home Assistant app packages `bridge/`.
Their owning Makefiles build these inputs before the consuming image or binary.

## No unchecked code

Every language passes a strict, pinned check in `nix flake check` or `make lint`:
Rust through rustfmt and `clippy -D warnings`, Python through ruff and
`mypy --strict` (tests included), the web pages through Biome and `tsc`. Host-side
Python lives in `tools/`, never as loose scripts. If you add a file type,
add its check to the owning component's lint target.

## A change is ready only when it is clean

A change is ready to commit only when the changed components build, pass tests,
and pass formatting and lint. Run `nix flake check` for Rust, Nix and the web
pages, and the matching `make <component>-lint`, `make <component>-test`, and build target when
one applies. Run `make lint && make test` only for cross-component, CI, release,
or integration changes, or when explicitly requested. A console-only change needs no local firmware build
or test: CI runs them, because the image embeds the console.

A change also updates any documentation it makes stale, in the same change. If
the diff alters behavior a doc, comment, or example describes, correct that
prose too — a `README.md`, `docs/` page, or contract table that now describes
the old behavior is part of the change, not a follow-up. Grep the docs for the
names and paths the change touches before calling it ready.

## Prove firmware where it can fail

Prove a firmware change on the target that can actually show it failing, and
prefer the cheaper one. The QEMU smoke (`make tools-smoke-qemu`) is sufficient
when the changed behavior runs there, which covers boot and mode selection,
provisioning and factory reset, the HTTP API and its authentication, NVS
persistence across reboots, and OTA install, rollback, and signature
rejection. A change that one of those exercises does not need hardware.

Real hardware is required when the change depends on what the emulator does
not have: the audio codec and I2S capture, Wi-Fi and its fallback, LEDs and
buttons, the PCM transport to a bridge, or heap and timing behavior under a
live network. Memory and TLS faults are the clearest case. The OTA download
that exhausted the heap mid-transfer passed every emulated run and failed only
on a device, because nothing in QEMU reproduces a megabyte of real TLS records
landing on a fragmented heap.

Install a hardware proof over the custom OTA path: the console's developer
install under Maintenance → Updates, or `POST /api/ota/update` with `url` and
`sha256`. Serial flashing is for repartitioning, bootloader work, and
recovery. Your device's address and admin key live in the gitignored root
`.env` (see `.env.example`).

## Keep lab details out of public artifacts

Real device addresses, hostnames, network names, and keys belong only in the
gitignored `.env`. Never put them in code, tests, docs, commits, issues, or
pull requests — use documentation addresses (`192.0.2.x`) and neutral
hostnames in examples. Check the artifact before publishing, not after.

## Keep tools out of the host

Tools come from the flake or from a component's container image, never from the
host. `nix develop` has the ones that run outside a container, such as cargo for
the core and `espflash` for the serial port, which containers cannot reach on
macOS.

## Use branches and pull requests

Do not push directly to `mainline`. Make changes on a feature branch and open
a pull request on GitHub.

## Use Conventional Commits

Use **Conventional Commits** (`feat:`, `fix:`, `ci:`, `docs:`, `refactor:`, …).

## Do not commit generated or local-only files

Build outputs (`dist/`, `target/`, `.embuild/`), captures
(`captures/`, `analysis-data/`), and secrets (`.env`) stay out of git. See `.gitignore`; extend it if needed.

## Releases are release-please's job

Never bump version files or edit `ha-addon/CHANGELOG.md` by hand: land a
Conventional Commit and let the release PR carry it. The
[release steps](CONTRIBUTING.md#releases) own the flow.

## Docs win on conflict

If anything here conflicts with `README.md`, `CONTRIBUTING.md`, or `docs/`, the docs win and this
file is stale — update it.
