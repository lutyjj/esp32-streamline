include ../mk/common.mk

# What the pages need beside a real bridge, which runs from its container image. The
# flake builds and checks the pages; `pnpm dev` serves them against a device.
BRIDGE_IMAGE := esp32-streamline-bridge:$(call toml_version,../bridge/pyproject.toml)
BRIDGE_TOKEN ?= streamline-dev-bridge-token
BRIDGE_PORT ?= 8088
# BRIDGE_FLAGS='-p 39000:39000' lets a real device stream into the bridge.
BRIDGE_FLAGS ?=

# Starts a fresh bridge, with a source that streams the firmware's conformance frames
# into it, and stops both when the caller's shell exits. No Sendspin server answers, so
# Music Assistant publishing stays connecting while pairing tokens still work.
define bridge_up
$(CONTAINER) rm -f $(BRIDGE)-source $(BRIDGE) >/dev/null 2>&1 || true; \
trap '$(CONTAINER) rm -f $(BRIDGE)-source $(BRIDGE) >/dev/null 2>&1' EXIT; \
$(CONTAINER) run -d --rm --name $(BRIDGE) -p 127.0.0.1:$(BRIDGE_PORT):8088 $(BRIDGE_FLAGS) \
	--tmpfs /tmp -e STREAMLINE_API_TOKEN=$(BRIDGE_TOKEN) $(BRIDGE_IMAGE) \
	--transport-state-file /tmp/transport.json --recordings-dir /tmp/recordings \
	--sendspin-server-url ws://127.0.0.1:9/sendspin --sendspin-state-dir /tmp/sendspin >/dev/null; \
$(CONTAINER) run -d --rm --name $(BRIDGE)-source --network container:$(BRIDGE) \
	-v "$(REPO_ROOT)/tools/src/streamline_tools/pcm_source.py:/pcm_source.py:ro" \
	-v "$(REPO_ROOT)/docs/pcm-frame-vectors.json:/vectors.json:ro" \
	--entrypoint python3 $(BRIDGE_IMAGE) -I /pcm_source.py /vectors.json 127.0.0.1 >/dev/null
endef

export STREAMLINE_BRIDGE := 127.0.0.1:$(BRIDGE_PORT)

.PHONY: bridge-image packages dev-mock e2e

bridge-image:
	$(MAKE) -C ../bridge image

packages:
	nix run ..#generate
	pnpm install --frozen-lockfile

# CONTRIBUTING.md#web-pages documents dev-mock.
dev-mock: BRIDGE := streamline-dev-bridge
dev-mock: packages bridge-image
	@set -e; $(bridge_up); VITE_MOCK=1 pnpm dev --host

e2e: BRIDGE := streamline-e2e-bridge
e2e: packages bridge-image
	@set -e; $(bridge_up); STREAMLINE_API_TOKEN=$(BRIDGE_TOKEN) pnpm e2e
