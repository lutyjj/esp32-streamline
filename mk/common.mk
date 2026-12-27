# Cross-cutting values for the root and component Makefiles; no component knowledge.

CONTAINER ?= $(shell command -v docker >/dev/null 2>&1 && echo docker || echo podman)

# $(call dotenv,NAME) reads one value from the gitignored root .env (see .env.example).
# One read per value, so make-hostile characters in a secret cannot break parsing.
REPO_ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))..)
dotenv = $(shell sed -n 's/^$(1)=//p' $(REPO_ROOT)/.env 2>/dev/null)

# The caller, so that a container leaves no files of another user.
CONTAINER_HOST_USER ?= $(shell id -u):$(shell id -g)

PYTHON_CACHE_VOLUME ?= esp32-streamline-python-cache
