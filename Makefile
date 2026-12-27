include mk/common.mk

VERSION ?= $(shell sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml)

# Command-line variables such as FEATURES already reach sub-makes through MAKEFLAGS.
export VERSION

.PHONY: check help lint test clean smoke-qemu firmware-check tools-check

check: firmware-check tools-check

help:
	@echo "The flake builds, formats, lints and tests the rest: nix fmt, nix flake check"
	@echo "Cross-project targets:"
	@echo "  make lint | test | check            run across every component"
	@echo "  make smoke-qemu                      build QEMU images and smoke the emulated device"
	@echo "  make <c>-check                       c = firmware | tools"
	@echo "  make <c>-<verb>                       forward <verb> to that component's Makefile,"
	@echo "                                        e.g. firmware-flash, tools-smoke-device"

lint: firmware-lint tools-lint

test: firmware-build tools-test

# Kept out of `make test`: it builds firmware images and boots an emulator.
smoke-qemu:
	$(MAKE) firmware-qemu-artifacts
	$(MAKE) tools-smoke-qemu

# Only the firmware leaves build artifacts on the host.
clean: firmware-clean

# The trailing `;` gives each an empty recipe, so the `<component>-%` rules do not
# also run a `check` sub-target.
firmware-check: firmware-lint firmware-ota-size-self-test firmware-artifacts ;
tools-check: tools-lock-check tools-lint tools-test tools-image tools-qemu-image ;

# Forward any `<component>-<verb>` to that component's Makefile.
firmware-%:
	$(MAKE) -C crates/streamline-firmware $*

tools-%:
	$(MAKE) -C tools $*
