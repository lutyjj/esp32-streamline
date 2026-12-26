from __future__ import annotations

import unittest
from collections.abc import Iterable
from pathlib import Path

from ruamel.yaml import YAML
from wcmatch import glob

REPO_ROOT = Path("/repo")
FILTERS_PATH = REPO_ROOT / ".github/ci-paths.yml"


class CiPathOwnershipTests(unittest.TestCase):
    def test_representative_paths_run_every_owner(self) -> None:
        cases = {
            "Makefile": ALL_FILTERS,
            "mk/common.mk": ALL_FILTERS,
            ".github/workflows/ci.yml": ALL_FILTERS,
            ".markdownlint.json": {"repository"},
            ".github/tool-images.Dockerfile": {"repository"},
            "lychee.toml": {"repository"},
            "SECURITY.md": {"repository"},
            "bridge/README.md": {"bridge", "repository", "web_e2e"},
            "crates/streamline-firmware/README.md": {"firmware", "qemu_smoke", "repository"},
            "ha-addon/DOCS.md": {"ha-addon", "repository"},
            "tools/README.md": {"repository", "tools"},
            "docs/pcm-protocol.md": {"bridge", "repository"},
            "docs/bridge-discovery.json": {"bridge", "repository"},
            "docs/pcm-frame-vectors.json": {"bridge", "ha-addon", "repository", "tools", "web_e2e"},
            "docs/openapi.json": {"bridge", "firmware", "ha-addon", "qemu_smoke", "repository", "web_e2e"},
            "tools/Dockerfile": {"qemu_smoke", "tools"},
            "tools/uv.lock": {"qemu_smoke", "repository", "tools"},
            "osv-scanner.toml": {"repository"},
            "web/src/device/main.tsx": {"bridge", "firmware", "ha-addon", "web_e2e"},
            "nix/default.nix": {"bridge", "firmware", "ha-addon", "web_e2e"},
            "nix/devshell.nix": {"web_e2e"},
            "nix/checks/web-tests.nix": set(),
            "pnpm-lock.yaml": {"bridge", "firmware", "ha-addon", "repository", "web_e2e"},
            "Cargo.lock": {"firmware", "qemu_smoke", "repository"},
            "components_esp32.lock": {"firmware", "qemu_smoke"},
            "crates/streamline-firmware/sdkconfig.defaults": {"firmware", "qemu_smoke", "repository"},
            "ha-addon/config.yaml": {"bridge", "ha-addon", "repository"},
            "tools/smoke/test_api.py": {"qemu_smoke", "tools"},
            "tools/src/streamline_tools/device/api.py": {"qemu_smoke", "tools"},
            "tools/src/streamline_tools/smoke.py": {"qemu_smoke", "tools"},
            "tools/src/streamline_tools/analysis/report.py": {"tools"},
            "crates/streamline-core/src/api.rs": {"firmware", "qemu_smoke"},
        }
        filters = load_filters()

        for path, expected in cases.items():
            with self.subTest(path=path):
                self.assertEqual(matching_filters(filters, path), expected)

    def test_ci_consumes_the_checked_path_matrix(self) -> None:
        workflow = (REPO_ROOT / ".github/workflows/ci.yml").read_text()

        self.assertIn("filters: .github/ci-paths.yml", workflow)


ALL_FILTERS = {
    "bridge",
    "firmware",
    "ha-addon",
    "qemu_smoke",
    "repository",
    "tools",
    "web_e2e",
}


def load_filters() -> dict[str, list[str]]:
    document = YAML(typ="safe", pure=True).load(FILTERS_PATH.read_text())
    if not isinstance(document, dict):
        raise TypeError(f"{FILTERS_PATH} must contain a mapping")
    return {str(name): list(flatten(patterns)) for name, patterns in document.items() if name not in {"shared", "web"}}


def flatten(values: object) -> Iterable[str]:
    if isinstance(values, str):
        yield values
        return
    if not isinstance(values, list):
        raise TypeError(f"path patterns must be strings or lists, got {type(values).__name__}")
    for value in values:
        yield from flatten(value)


def matching_filters(filters: dict[str, list[str]], path: str) -> set[str]:
    # GLOBSTAR and DOTGLOB mirror how dorny/paths-filter feeds patterns to
    # picomatch with `dot: true`.
    return {
        name for name, patterns in filters.items() if glob.globmatch(path, patterns, flags=glob.GLOBSTAR | glob.DOTGLOB)
    }
