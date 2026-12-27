"""Updates of an emulated device over the air, from a server of these tests."""

import hashlib
import threading
import time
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

# The last sector of an image is its signature sector, whose block has the RSA signature here.
_SIGNATURE = -4096 + 600


class UpdateServer(ThreadingHTTPServer):
    """Serves images to an emulated device. `/release.bin` redirects, as GitHub does."""

    daemon_threads = True

    def __init__(self, images: Path) -> None:
        super().__init__(("127.0.0.1", 0), _Handler)
        [update] = images.glob("qemu/*-ota.bin")
        [failing] = images.glob("qemu-fail-management/*-ota.bin")
        image = update.read_bytes()
        forged = bytearray(image)
        forged[_SIGNATURE] ^= 0xFF
        self.images = {
            "/release.bin": image,
            "/asset.bin": image,
            "/stalled.bin": image,
            "/unavailable.bin": image,
            "/forged.bin": bytes(forged),
            "/failing.bin": failing.read_bytes(),
        }
        self.stalled = threading.Event()
        self.closing = threading.Event()
        # The client's port of the last request for each path. One port is one connection.
        self.ports: dict[str, int] = {}

    def url(self, path: str) -> str:
        return f"http://{_HOST}:{self.server_port}{path}?token={_SECRET}"

    def install(self, path: str, device: Emulator, sha256: str | None = None) -> None:
        """Ask the device to install the image of `path`."""
        digest = sha256 or hashlib.sha256(self.images[path]).hexdigest()
        device.api.post("/api/ota/update", {"url": self.url(path), "sha256": digest}, status=202)


class _Handler(BaseHTTPRequestHandler):
    server: UpdateServer
    # The device can use a connection again.
    protocol_version = "HTTP/1.1"

    def do_GET(self) -> None:
        path = self.path.partition("?")[0]
        self.server.ports[path] = self.client_address[1]
        if path == "/unavailable.bin":
            self.send_error(503)
            return
        image = self.server.images[path]
        self.send_response(302 if path == "/release.bin" else 200)
        if path == "/release.bin":
            self.send_header("Location", self.server.url("/asset.bin"))
            image = b""
        self.send_header("Content-Length", str(len(image)))
        self.end_headers()
        try:
            if path == "/stalled.bin":
                self.wfile.write(image[:4096])
                self.server.stalled.set()
                self._trickle(image[4096:])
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
    ("path", "sha256", "reason"),
    [
        ("/release.bin", "0" * 64, "checksum"),
        # Its checksum is right. Another key could have signed it.
        ("/forged.bin", None, "signature"),
        ("/unavailable.bin", None, "HTTP 503"),
    ],
)
def test_a_refused_update_leaves_the_device_running(
    provisioned_device: Emulator, update_server: UpdateServer, path: str, sha256: str | None, reason: str
) -> None:
    update_server.install(path, provisioned_device, sha256)
    ota = _wait_for_failure(provisioned_device)
    assert reason.lower() in ota["message"].lower(), ota
    assert (ota["last_result"], ota["running_slot"]) == ("failed", "ota_0"), ota
    log = provisioned_device.api.get("/api/logs").json()["current"]["text"]
    assert "OTA update failed:" in log
    assert _SECRET not in log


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

    # A handler would refuse the empty forms with 400.
    for path in (
        "/api/restart",
        "/api/factory-reset",
        "/api/ota/rollback",
        "/api/settings/target",
        "/api/settings/wifi",
    ):
        assert "firmware update or check is in progress" in device.post(path, {}, status=409).text, path
    device.post("/api/settings/name", {"name": "during-update"})
    assert _status(provisioned_device)["ota"]["phase"] == "downloading"
