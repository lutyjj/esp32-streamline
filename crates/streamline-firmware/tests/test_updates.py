"""Updates of an emulated device over the air, from a server of these tests."""

import threading
import time
from collections import defaultdict
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import pytest
from conftest import PROVISIONED, SETUP, BootDevice, commission
from device_api import DeviceApi
from emulator import Emulator

# What the bootloader prints for each slot of partitions.csv. A new device has the first.
_FIRST_SLOT = "Loaded app from partition at offset 0x20000"
_SECOND_SLOT = "Loaded app from partition at offset 0x210000"
_DOWNLOAD_TIMEOUT = 180.0

# The host's loopback, as an emulated device reaches it.
_HOST = "10.0.2.2"
# In every address, where the token of a private download would be.
_SECRET = "private-download-token"

# Where an emulated device looks for releases (`LATEST_IMAGE` in ota.rs).
_RELEASE_PORT = 8463

# The version in the header of an image.
_VERSION = slice(48, 80)

# The last sector of an image is its signature sector, whose block has the RSA signature here.
_SIGNATURE = -4096 + 600


class UpdateServer(ThreadingHTTPServer):
    """Serves images to an emulated device. `/release.bin` redirects, as GitHub does."""

    daemon_threads = True

    def __init__(self, images: Path, port: int = 0) -> None:
        super().__init__(("127.0.0.1", port), _Handler)
        image = (images / "qemu/streamline-ota.bin").read_bytes()
        failing = (images / "qemu-fail-management/streamline-ota.bin").read_bytes()
        forged = bytearray(image)
        forged[_SIGNATURE] ^= 0xFF
        self.images = {
            "/release.bin": image,
            "/asset.bin": image,
            "/stalled.bin": image,
            "/silent.bin": image,
            "/headers.bin": image,
            "/loop.bin": b"",
            "/held-redirect.bin": b"",
            "/page.html": b"<!doctype html>" + b" " * 1000,
            "/forged.bin": bytes(forged),
            "/failing.bin": failing,
        }
        self.stalled = threading.Event()
        self.closing = threading.Event()
        # The client's port of each request for a path. One port is one connection.
        self.ports: defaultdict[str, list[int]] = defaultdict(list)

    def url(self, path: str) -> str:
        return f"http://{_HOST}:{self.server_port}{path}?token={_SECRET}"

    def install(self, path: str, device: Emulator) -> None:
        """Ask the device to install the image of `path`."""
        device.api.post("/api/ota/update", {"url": self.url(path)}, status=202)


class _Handler(BaseHTTPRequestHandler):
    server: UpdateServer
    # The device can use a connection again.
    protocol_version = "HTTP/1.1"

    def do_GET(self) -> None:
        path = self.path.partition("?")[0]
        self.server.ports[path].append(self.client_address[1])
        image = self.server.images.get(path)
        if image is None:
            self.send_error(503)
            return
        target = {
            "/release.bin": "/asset.bin",
            "/loop.bin": "/loop.bin",
            "/held-redirect.bin": "/asset.bin",
        }.get(path)
        self.send_response(302 if target else 200)
        if target:
            self.send_header("Location", self.server.url(target) + "&signature=" + "0" * 1500)
            image = b"x" if path == "/held-redirect.bin" else b""
        self.send_header("Content-Length", str(len(image)))
        self.end_headers()
        try:
            if path == "/stalled.bin":
                self.wfile.write(image[:4096])
                self.server.stalled.set()
                self._trickle(image[4096:])
            elif path in ("/silent.bin", "/headers.bin", "/held-redirect.bin"):
                self.wfile.write(image[: 4096 if path == "/silent.bin" else 0])
                self.server.closing.wait()
            else:
                self.wfile.write(image)
        except ConnectionError:
            pass  # The device stopped.

    def _trickle(self, image: bytes) -> None:
        """Send a byte each second, so that the device waits and does not give up."""
        for byte in image:
            if self.server.closing.wait(1.0):
                return
            self.wfile.write(bytes([byte]))

    def log_message(self, format: str, *args: object) -> None:
        pass


@pytest.fixture
def update_server(test_images: Path) -> Iterator[UpdateServer]:
    with UpdateServer(test_images) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        yield server
        server.closing.set()
        server.shutdown()


def _status(device: Emulator) -> Any:
    """The device's status, after a check that neither it nor the log on the serial port has the secret."""
    response = device.api.get("/api/status")
    assert _SECRET not in response.text, "the status has the address of a private download"
    assert _SECRET.encode() not in device.output(), "the serial port has the address of a private download"
    return response.json()


def _wait_for_failure(device: Emulator) -> Any:
    """Wait until an update fails. A device that still answers did not restart."""
    deadline = time.monotonic() + _DOWNLOAD_TIMEOUT
    while (ota := _status(device)["ota"])["phase"] != "failed":
        assert time.monotonic() < deadline, ota
        time.sleep(0.5)
    return ota


def test_an_update_and_a_rollback_each_start_the_other_slot(
    provisioned_device: Emulator, boot_device: BootDevice, update_server: UpdateServer
) -> None:
    before = _status(provisioned_device)
    assert (before["ota"]["last_result"], before["ota"]["running_slot"]) == ("none", "ota_0"), before["ota"]

    update_server.install("/release.bin", provisioned_device)
    provisioned_device.wait_for_restart(_DOWNLOAD_TIMEOUT)
    assert _SECRET.encode() not in provisioned_device.output()
    assert update_server.ports["/release.bin"] == update_server.ports["/asset.bin"], "a redirect opened a connection"

    updated = boot_device(_SECOND_SLOT, PROVISIONED, flash=provisioned_device.flash)
    after = _status(updated)
    assert after["mode"] == "provisioned"
    assert "installed custom image" in after["diagnostics"]["last_ota"]
    assert (after["ota"]["last_result"], after["ota"]["running_slot"]) == ("installed", "ota_1"), after["ota"]
    assert after["system"]["boot"] != before["system"]["boot"]

    updated.api.post("/api/restart")
    updated.wait_for_restart()
    confirmed = boot_device(_SECOND_SLOT, PROVISIONED, flash=updated.flash)
    ota = _status(confirmed)["ota"]
    assert (ota["running_slot"], ota["rollback_version"]) == ("ota_1", before["firmware_version"]), ota

    confirmed.api.post("/api/ota/rollback")
    confirmed.wait_for_restart()
    rolled_back = boot_device(_FIRST_SLOT, PROVISIONED, flash=confirmed.flash)
    ota = _status(rolled_back)["ota"]
    assert (ota["last_result"], ota["running_slot"]) == ("rolled-back", "ota_0"), ota


def test_the_setup_of_an_updated_device_keeps_the_update(boot_device: BootDevice, update_server: UpdateServer) -> None:
    # Setup does not confirm the update, so the bootloader could return to the first slot.
    device = boot_device(SETUP)
    update_server.install("/release.bin", device)
    device.wait_for_restart(_DOWNLOAD_TIMEOUT)
    updated = boot_device(_SECOND_SLOT, SETUP, flash=device.flash)
    commission(updated)
    boot_device(_SECOND_SLOT, PROVISIONED, flash=device.flash)


def test_an_update_without_management_rolls_back_and_states_why(
    provisioned_device: Emulator, boot_device: BootDevice, update_server: UpdateServer
) -> None:
    update_server.install("/failing.bin", provisioned_device)
    provisioned_device.wait_for_restart(_DOWNLOAD_TIMEOUT)

    failed = boot_device(flash=provisioned_device.flash)
    failed.expect(_SECOND_SLOT)
    failed.expect("firmware startup failed:")
    failed.wait_for_restart()

    recovered = boot_device(_FIRST_SLOT, PROVISIONED, flash=provisioned_device.flash)
    status = _status(recovered)
    assert "management startup failed" in status["diagnostics"]["last_ota"]
    assert "returned HTTP 404" in status["diagnostics"]["last_ota"]
    assert status["ota"]["last_result"] == "rolled-back", status["ota"]


@pytest.mark.parametrize(
    ("path", "reason"),
    [
        ("/forged.bin", "no valid signature"),
        ("/unavailable.bin", "HTTP 503"),
        ("/page.html", "not a firmware image"),
        ("/silent.bin", "stopped sending"),
        ("/headers.bin", "stopped sending"),
        ("/held-redirect.bin", "stopped sending"),
        ("/loop.bin", "too many redirects"),
    ],
)
def test_a_refused_update_leaves_the_device_running(
    provisioned_device: Emulator, update_server: UpdateServer, path: str, reason: str
) -> None:
    update_server.install(path, provisioned_device)
    ota = _wait_for_failure(provisioned_device)
    assert reason in ota["message"], ota
    assert (ota["last_result"], ota["running_slot"]) == ("failed", "ota_0"), ota
    log = provisioned_device.api.get("/api/logs").json()["current"]["text"]
    assert "OTA update failed:" in log
    assert _SECRET not in log


def test_a_device_finds_and_installs_only_a_newer_release(provisioned_device: Emulator, test_images: Path) -> None:
    def ask(operation: str) -> Any:
        provisioned_device.api.post(f"/api/ota/{operation}", {}, status=202)
        deadline = time.monotonic() + _DOWNLOAD_TIMEOUT
        while (ota := _status(provisioned_device)["ota"])["busy"]:
            assert time.monotonic() < deadline, ota
            time.sleep(0.5)
        return ota

    with UpdateServer(test_images, _RELEASE_PORT) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        unavailable = ask("check")
        assert (unavailable["phase"], "HTTP 503" in unavailable["message"]) == ("failed", True), unavailable
        assert len(server.ports["/streamline-ota.bin"]) == 2, "a failed check repeats once"

        image = server.images["/asset.bin"]
        server.images["/streamline-ota.bin"] = image
        for operation in ("check", "update"):
            current = ask(operation)
            assert current["phase"] == "up-to-date", current

        newer = bytearray(image)
        newer[_VERSION] = b"99.0.0".ljust(32, b"\0")
        server.images["/streamline-ota.bin"] = bytes(newer)
        found = ask("check")
        assert (found["phase"], found["latest_version"]) == ("update-available", "99.0.0"), found
        # The signature does not cover the changed version.
        refused = ask("update")
        assert (refused["phase"], refused["bytes_written"]) == ("failed", len(image)), refused
        assert "install 99.0.0 failed: the image has no valid signature" in refused["message"], refused
        server.shutdown()


def test_a_restart_during_an_update_leaves_a_note(
    provisioned_device: Emulator, boot_device: BootDevice, update_server: UpdateServer
) -> None:
    update_server.install("/stalled.bin", provisioned_device)
    assert update_server.stalled.wait(30)
    assert _status(provisioned_device)["ota"]["phase"] == "downloading"
    provisioned_device.stop()

    restarted = boot_device(PROVISIONED, flash=provisioned_device.flash)
    status = _status(restarted)
    assert "installing custom image (did not finish)" in status["diagnostics"]["last_ota"]
    assert status["ota"]["last_result"] == "failed", status["ota"]


def test_an_update_refuses_every_request_that_restarts(
    provisioned_device: Emulator, update_server: UpdateServer
) -> None:
    device: DeviceApi = provisioned_device.api
    update_server.install("/stalled.bin", provisioned_device)
    assert update_server.stalled.wait(30)

    # A handler would refuse the empty bodies with 400.
    for refusal in (
        device.post("/api/restart", status=409),
        device.post("/api/factory-reset", status=409),
        device.post("/api/ota/rollback", status=409),
        device.put("/api/settings/target", {}, status=409),
        device.put("/api/settings/wifi", {}, status=409),
    ):
        assert "firmware update or check is in progress" in refusal.text, refusal.request.path_url
    device.put("/api/settings/name", {"name": "during-update"})
    assert _status(provisioned_device)["ota"]["phase"] == "downloading"
