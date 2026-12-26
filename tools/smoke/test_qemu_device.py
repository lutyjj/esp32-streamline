"""Emulated-device smoke: boot, provisioning, security, recovery, and OTA.

These tests need what only the QEMU target offers — a fresh unprovisioned
flash, serial boot expectations, and destructive lifecycle transitions — so
they carry the `emulated` marker and skip on hardware targets. The
device-agnostic API contract lives in `test_device_api.py`.
"""

import dataclasses
import errno
import hashlib
import http.server
import itertools
import json
import re
import signal
import socket
import threading
import time
from collections.abc import Callable, Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

import pytest
from conftest import ADMIN_KEY, API_TIMEOUT, CONSOLE_READY, WIFI_PASSWORD, EmulatedDevice, expect_marker

from streamline_tools.device.api import wait_for_api
from streamline_tools.device.boot_log import without_interrupt_log_lines
from streamline_tools.device.emulator import EmulatorExited, wait_for_restart

pytestmark = pytest.mark.emulated

# QEMU's user-mode network exposes the host loopback to the guest here.
_SLIRP_HOST_ALIAS = "10.0.2.2"
# The two-slot layout from crates/streamline-firmware/partitions.csv: a fresh image
# boots ota_0, and a successful OTA must land in and boot from ota_1.
_OTA_1_OFFSET = "0x210000"
# The `nvs` and `coredump` partitions from the same table.
_NVS = (0x9000, 0x6000)
_COREDUMP = (0x12000, 0xE000)
_OTA_URL_CANARY = "ota-url-private-canary"


def test_http_connections_during_startup_do_not_abort(
    boot_device: Callable[..., EmulatedDevice], api_methods: dict[str, frozenset[str]]
) -> None:
    # Start clients before waiting for the server's serial readiness markers.
    device = boot_device()
    address = urlsplit(device.api.base_url)
    assert address.hostname is not None and address.port is not None
    stop = threading.Event()

    # Every declared path, so the storm spans the whole route table; a GET to
    # a POST-only route is refused before its handler runs.
    paths = sorted(api_methods)

    def connect_and_close(offset: int) -> None:
        for path in itertools.islice(itertools.cycle(paths), offset, None):
            if stop.is_set():
                return
            request = f"GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".encode()
            try:
                with socket.create_connection(
                    (str(address.hostname), int(address.port or 80)), timeout=0.2
                ) as connection:
                    connection.sendall(request)
            except OSError:
                pass
            stop.wait(0.01)

    clients = [threading.Thread(target=connect_and_close, args=(offset,)) for offset in range(4)]
    for client in clients:
        client.start()
    try:
        expect_marker(device.dut, "management listener initialized")
        expect_marker(device.dut, "setup console started")
        startup = expect_marker(device.dut, CONSOLE_READY)
    finally:
        stop.set()
        for client in clients:
            client.join()
    # Every route registers before the network comes up, so no startup request
    # can meet a route table that is still being filled in.
    missed = re.findall(rb"URI '[^']*' not found", without_interrupt_log_lines(startup))
    assert not missed, f"startup requests missed registered routes: {missed}"
    ready = wait_for_api(device.api.fetch, API_TIMEOUT)
    assert ready.passed, ready.detail


def test_boot_returns_once_qemu_holds_the_forwarded_port(boot_device: Callable[..., EmulatedDevice]) -> None:
    # Any socket could take a port released for QEMU before QEMU binds it.
    port = urlsplit(boot_device().api.base_url).port
    assert port is not None
    with socket.socket() as other, pytest.raises(OSError) as taken:
        other.bind(("127.0.0.1", port))
    assert taken.value.errno == errno.EADDRINUSE


# A guest panic ends QEMU under -no-reboot; a signal ends it the same way at a known point.
def test_a_serial_wait_fails_promptly_once_qemu_exits(boot_device: Callable[..., EmulatedDevice]) -> None:
    device = boot_device()
    device.dut.qemu.send_signal(signal.SIGTERM)
    started = time.monotonic()
    with pytest.raises(EmulatorExited) as exited:
        expect_marker(device.dut, CONSOLE_READY)
    assert time.monotonic() - started < 10, "the serial wait outlived QEMU"
    assert "terminating on signal 15" in str(exited.value), "the failure omits QEMU's last output"


def test_an_api_wait_fails_promptly_once_qemu_exits(boot_device: Callable[..., EmulatedDevice]) -> None:
    device = boot_device()
    device.dut.qemu.send_signal(signal.SIGTERM)
    started = time.monotonic()
    with pytest.raises(EmulatorExited) as exited:
        wait_for_api(device.api.fetch, API_TIMEOUT)
    assert time.monotonic() - started < 10, "the API wait outlived QEMU"
    assert "terminating on signal 15" in str(exited.value), "the failure omits QEMU's last output"


@dataclasses.dataclass(frozen=True)
class ServedOtaImage:
    download_url: str
    unavailable_url: str
    stalled_url: str
    forged_url: str
    sha256: str
    forged_sha256: str
    management_failure_url: str
    management_failure_sha256: str
    stall_started: threading.Event
    release_stall: threading.Event
    # Each request path's latest client port: one port is one connection.
    peer_ports: dict[str, int]


# The application image ends with a 4 KB Secure Boot v2 signature sector; the
# signature block sits at its start. Corrupting a byte well inside that block
# leaves the image the digest covers untouched but makes the RSA signature fail
# to verify, standing in for firmware the device's key did not sign.
_SIGNATURE_SECTOR_BYTES = 4096
_SIGNATURE_BLOCK_OFFSET = 600


def _forge_signature(image: bytes) -> bytes:
    forged = bytearray(image)
    target = len(forged) - _SIGNATURE_SECTOR_BYTES + _SIGNATURE_BLOCK_OFFSET
    forged[target] ^= 0xFF
    return bytes(forged)


def _expect_api_up(device: EmulatedDevice) -> None:
    ready = wait_for_api(device.api.fetch, API_TIMEOUT)
    assert ready.passed, ready.detail


def _partition_bytes(flash: Path, partition: tuple[int, int]) -> bytes:
    offset, size = partition
    with flash.open("rb") as image:
        image.seek(offset)
        return image.read(size)


def _mode(device: EmulatedDevice) -> str:
    code, body = device.api.fetch("/api/status")
    assert code == 200, f"GET /api/status returned HTTP {code}"
    mode = json.loads(body)["mode"]
    assert isinstance(mode, str)
    return mode


def _ota(device: EmulatedDevice) -> dict[str, Any]:
    code, body = device.api.fetch("/api/status")
    assert code == 200, f"GET /api/status returned HTTP {code}"
    ota: dict[str, Any] = json.loads(body)["ota"]
    return ota


def _led_role(device: EmulatedDevice, led_id: str) -> str:
    code, body = device.api.fetch("/api/settings")
    assert code == 200, f"GET /api/settings returned HTTP {code}"
    roles = {entry["id"]: entry["role"] for entry in json.loads(body)["led_roles"]}
    assert led_id in roles, f"settings did not report LED {led_id!r}: {roles}"
    return str(roles[led_id])


def _button_action(device: EmulatedDevice, button_id: str) -> str:
    code, body = device.api.fetch("/api/settings")
    assert code == 200, f"GET /api/settings returned HTTP {code}"
    actions = {entry["id"]: entry["action"] for entry in json.loads(body)["button_actions"]}
    assert button_id in actions, f"settings did not report button {button_id!r}: {actions}"
    return str(actions[button_id])


def _wait_for_ota_phase(device: EmulatedDevice, phase: str, timeout: float) -> dict[str, Any]:
    """Poll `/api/status` until the OTA worker reports `phase`.

    A device that answers this poll is one that did not reboot: a successful
    install reboots (ending the QEMU process under `-no-reboot`), so reaching a
    non-`installed` terminal phase while still serving HTTP is itself the proof
    the failure path left the running slot in place."""
    deadline = time.monotonic() + timeout
    last = "no status response"
    while time.monotonic() < deadline:
        try:
            code, body = device.api.fetch("/api/status")
        except OSError as error:
            last = str(error)
        else:
            if code == 200:
                ota = json.loads(body)["ota"]
                assert isinstance(ota, dict)
                if ota["phase"] == phase:
                    return ota
                last = f"phase={ota['phase']}"
        time.sleep(2.0)
    raise AssertionError(f"OTA did not reach phase {phase!r} within {timeout:.0f}s: {last}")


def _assert_ota_url_private(device: EmulatedDevice) -> dict[str, Any]:
    code, body = device.api.fetch("/api/status")
    assert code == 200, f"GET /api/status returned HTTP {code}"
    assert _OTA_URL_CANARY.encode() not in body, "custom OTA query leaked through device status or diagnostics"
    status: dict[str, Any] = json.loads(body)
    return status


def _assert_ota_url_absent_from_serial(device: EmulatedDevice) -> None:
    output = Path(device.dut.logfile).read_text(encoding="utf-8", errors="replace")
    assert _OTA_URL_CANARY not in output, "custom OTA query leaked through serial output"


def test_fresh_boot_reaches_setup_console(boot_device: Callable[..., EmulatedDevice]) -> None:
    device = boot_device(until="using board descriptor '")
    expect_marker(device.dut, "emulated ethernet up", timeout=30)
    expect_marker(device.dut, "setup console started", timeout=30)
    expect_marker(device.dut, CONSOLE_READY, timeout=30)
    _expect_api_up(device)
    assert _mode(device) == "setup"


def test_setup_mode_stages_settings_and_refuses_what_needs_commissioning(
    boot_device: Callable[..., EmulatedDevice],
) -> None:
    """Emulated: needs a device on a fresh unprovisioned flash."""
    setup_boot = boot_device(until=("setup console started", CONSOLE_READY))
    _expect_api_up(setup_boot)
    assert _mode(setup_boot) == "setup"

    # A settings write that commissioning does not gate applies to the running
    # configuration instead of failing on the Wi-Fi credentials it never sent.
    # One that a boot applies waits for commissioning instead of restarting,
    # since a restart would discard what it staged.
    staged = {
        "/api/settings/name": {"name": "staged-name"},
        "/api/settings/audio": {"input_line": "1", "input_gain": "0", "adc_attenuation_db": "9"},
        "/api/settings/target": {"target_host": "192.0.2.20", "target_port": "39001"},
        "/api/settings/analog-passthrough": {"enabled": "true"},
        "/api/settings/firmware": {"auto_update_schedule": "disabled"},
    }
    for path, fields in staged.items():
        code, body = setup_boot.api.post_form(path, fields)
        assert code == 200 and json.loads(body) == {"ok": True}, (
            f"setup-mode {path} was answered with HTTP {code}: {body[:200]!r}"
        )
    expected = {
        "device_name": "staged-name",
        "input_line": 1,
        "adc_attenuation_db": 9,
        "target_host": "192.0.2.20",
        "target_port": 39001,
        "analog_passthrough_enabled": True,
        "auto_update_schedule": "disabled",
    }
    code, body = setup_boot.api.fetch("/api/settings")
    assert code == 200
    settings = json.loads(body)
    assert {key: settings[key] for key in expected} == expected

    # A transport key binds to a bridge and must survive the reboot that
    # activates it, so it names that precondition rather than staging.
    code, body = setup_boot.api.post_form("/api/transport/keys/stage", {})
    assert code == 503, f"setup-mode key staging was answered with HTTP {code}: {body[:200]!r}"

    # Commissioning carries the staged values into the first persisted generation.
    code, body = setup_boot.api.post_form(
        "/api/settings/wifi",
        {"ssid": "qemu-smoke-lab", "password": WIFI_PASSWORD, "admin_key": ADMIN_KEY},
    )
    assert code == 200, f"commissioning write returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(setup_boot.dut, 60)
    provisioned = boot_device(
        flash=setup_boot.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(provisioned)
    code, body = provisioned.api.fetch("/api/settings")
    assert code == 200
    settings = json.loads(body)
    assert {key: settings[key] for key in expected} == expected


def test_a_restart_before_commissioning_keeps_profiles_but_leaves_none_active(
    boot_device: Callable[..., EmulatedDevice],
) -> None:
    """Emulated: needs a device on a fresh unprovisioned flash."""

    def catalog(device: EmulatedDevice) -> dict[str, Any]:
        code, body = device.api.fetch("/api/audio-profiles")
        assert code == 200
        answer: dict[str, Any] = json.loads(body)
        return answer

    setup_boot = boot_device(until=("setup console started", CONSOLE_READY))
    _expect_api_up(setup_boot)
    levels = {"input_line": 1, "input_gain": 0, "adc_attenuation_db": 9}
    saved = catalog(setup_boot) | {"profiles": [{"id": "vinyl", "name": "Vinyl", "audio": levels}]}
    for path, fields in [
        ("/api/settings/audio-profiles", {"catalog": json.dumps(saved)}),
        ("/api/settings/audio-profile", {"profile_id": "vinyl"}),
    ]:
        code, body = setup_boot.api.post_form(path, fields)
        assert code == 200, f"setup-mode {path} was answered with HTTP {code}: {body[:200]!r}"
    assert catalog(setup_boot) == saved | {"active_profile_id": "vinyl"}

    # The levels the profile staged go with this restart; the catalog is durable.
    code, body = setup_boot.api.post_form("/api/restart", {})
    assert code == 200, f"restart was answered with HTTP {code}: {body[:200]!r}"
    wait_for_restart(setup_boot.dut, 60)
    restarted = boot_device(flash=setup_boot.flash, until=("setup console started", CONSOLE_READY))
    _expect_api_up(restarted)
    assert catalog(restarted) == saved

    code, body = restarted.api.post_form(
        "/api/settings/wifi",
        {"ssid": "qemu-smoke-lab", "password": WIFI_PASSWORD, "admin_key": ADMIN_KEY},
    )
    assert code == 200, f"commissioning write returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(restarted.dut, 60)
    provisioned = boot_device(
        flash=restarted.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(provisioned)
    assert catalog(provisioned) == saved


def test_an_open_network_commissions_only_by_explicit_choice_and_persists(
    boot_device: Callable[..., EmulatedDevice],
) -> None:
    """Emulated: needs a device on a fresh unprovisioned flash."""
    setup_boot = boot_device(until=("setup console started", CONSOLE_READY))
    _expect_api_up(setup_boot)
    # Without the choice a blank password keeps a stored one, which a fresh device lacks.
    for fields, reason in [
        ({"ssid": "qemu-open-lab", "admin_key": ADMIN_KEY}, "needs its password"),
        (
            {"ssid": "qemu-open-lab", "password": WIFI_PASSWORD, "open_network": "true", "admin_key": ADMIN_KEY},
            "has no password",
        ),
    ]:
        code, body = setup_boot.api.post_form("/api/settings/wifi", fields)
        assert code == 400, f"{sorted(fields)} was answered with HTTP {code}: {body[:200]!r}"
        refusal = json.loads(body)
        assert refusal["field"] == "password" and reason in refusal["error"], refusal
    code, body = setup_boot.api.post_form(
        "/api/settings/wifi",
        {"ssid": "qemu-open-lab", "open_network": "true", "admin_key": ADMIN_KEY},
    )
    assert code == 200, f"open commissioning write returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(setup_boot.dut, 60)

    provisioned = boot_device(
        flash=setup_boot.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(provisioned)
    code, body = provisioned.api.fetch("/api/settings")
    assert code == 200
    settings = json.loads(body)
    assert (settings["ssid"], settings["open_network"]) == ("qemu-open-lab", True)
    # Leaving an open network for a protected one needs its password.
    code, body = provisioned.api.post_form("/api/settings/wifi", {"ssid": "qemu-smoke-lab"})
    assert code == 400 and json.loads(body)["field"] == "password", (
        f"a protected network without a password was answered with HTTP {code}: {body[:200]!r}"
    )


def test_provisioning_persists_across_reboot(provisioned_device: EmulatedDevice) -> None:
    # The fixture performed the commissioning write and the reboot; what is
    # left to assert is the durable outcome.
    assert _mode(provisioned_device) == "provisioned"
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    version = json.loads(body)["firmware_version"]
    assert isinstance(version, str) and version


def test_profile_snapshots_survive_repeated_nvs_replacement_and_reboot(
    provisioned_device: EmulatedDevice,
    boot_device: Callable[..., EmulatedDevice],
) -> None:
    # Reboot and flash-capacity pressure require a disposable commissioned device.
    code, body = provisioned_device.api.fetch("/api/audio-profiles")
    assert code == 200
    catalog = json.loads(body)
    code, body = provisioned_device.api.fetch("/api/settings")
    assert code == 200
    settings = json.loads(body)
    audio = {key: settings[key] for key in ("input_line", "input_gain", "adc_attenuation_db")}
    catalog["profiles"] = [{"id": str(index) + "x" * 31, "name": "🎵" * 32, "audio": audio} for index in range(8)]
    for generation in range(32):
        catalog["profiles"][0]["name"] = str(generation) + "🎵" * 30
        code, body = provisioned_device.api.post_form(
            "/api/settings/audio-profiles", {"catalog": json.dumps(catalog, ensure_ascii=False)}
        )
        assert code == 200, (generation, code, body[:200])
    provisioned_device.dut.qemu.terminate()
    rebooted = boot_device(
        flash=provisioned_device.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(rebooted)
    code, body = rebooted.api.fetch("/api/audio-profiles")
    assert code == 200
    assert json.loads(body) == catalog
    assert rebooted.api.post_form("/api/unlock", {})[0] == 200


def test_bridge_discovery_ends_within_its_browse_window(provisioned_device: EmulatedDevice) -> None:
    # The HTTP task serves one request at a time, so the second request waits
    # behind the first one's browse and must reuse its bridges.
    started = time.monotonic()
    with ThreadPoolExecutor(max_workers=2) as clients:
        answers = list(clients.map(provisioned_device.api.fetch, ["/api/bridges"] * 2))

    for code, body in answers:
        assert code == 200, f"discovery answered HTTP {code}: {body[:200]!r}"
        # QEMU's user-mode network carries no multicast, so no bridge can answer.
        assert json.loads(body) == {"bridges": []}
    # One three-second browse answers both; a second browse would end at six seconds or later.
    elapsed = time.monotonic() - started
    assert elapsed < 6, f"two discovery requests took {elapsed:.1f}s, more than one browse"


def test_provisioned_device_gates_writes_behind_the_key(provisioned_device: EmulatedDevice) -> None:
    stranger = dataclasses.replace(provisioned_device.api, admin_key=None)
    code, _ = stranger.post_form("/api/settings/name", {"name": "intruder"})
    assert code == 401, f"unkeyed write was answered with HTTP {code}"

    imposter = dataclasses.replace(provisioned_device.api, admin_key="wrong-key-entirely")
    code, _ = imposter.post_form("/api/settings/name", {"name": "intruder"})
    assert code == 401, f"wrongly keyed write was answered with HTTP {code}"

    code, _ = provisioned_device.api.post_form("/api/settings/name", {"name": "qemu-renamed"})
    assert code == 200, f"keyed write was answered with HTTP {code}"
    code, body = provisioned_device.api.fetch("/api/settings")
    assert code == 200 and "qemu-renamed" in body.decode(errors="replace")


def test_local_output_intent_and_fault_are_reversible_without_a_codec(
    provisioned_device: EmulatedDevice,
) -> None:
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    status = json.loads(body)
    if status["capabilities"]["analog_passthrough"] is None:
        pytest.skip("the emulated board does not advertise a local output")

    code, body = provisioned_device.api.post_form("/api/settings/analog-passthrough", {"enabled": "true"})
    assert code == 503, f"unavailable local output was answered with HTTP {code}: {body[:200]!r}"
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    output = json.loads(body)["analog_passthrough"]
    assert output["enabled"] is True
    assert output["active"] is False
    assert isinstance(output["fault"], str) and output["fault"]

    code, body = provisioned_device.api.post_form("/api/settings/analog-passthrough", {"enabled": "false"})
    assert code == 200, f"local output off was answered with HTTP {code}: {body[:200]!r}"
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    assert json.loads(body)["analog_passthrough"] == {
        "enabled": False,
        "active": False,
        "fault": None,
    }


def test_led_role_assignment_persists_and_is_reversible(
    provisioned_device: EmulatedDevice, boot_device: Callable[..., EmulatedDevice]
) -> None:
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    leds = json.loads(body)["capabilities"]["leds"]
    status_led = next((led for led in leds if led["default_role"] == "status"), None)
    if status_led is None:
        pytest.skip("the emulated board advertises no status LED")
    led_id = status_led["id"]

    # An unknown LED id is a bad request, not a silent no-op.
    code, body = provisioned_device.api.post_form("/api/settings/led", {"id": "no-such-led", "role": "on"})
    assert code == 400, f"unknown LED id was answered with HTTP {code}: {body[:200]!r}"

    # Turn the status light off; the indicator then has no visible LED.
    code, body = provisioned_device.api.post_form("/api/settings/led", {"id": led_id, "role": "off"})
    assert code == 200, f"LED off was answered with HTTP {code}: {body[:200]!r}"
    assert _led_role(provisioned_device, led_id) == "off"
    code, body = provisioned_device.api.fetch("/api/status")
    assert json.loads(body)["indicator"]["available"] is False

    # The assignment lives in NVS, not just memory: it survives a reboot.
    code, _ = provisioned_device.api.post_form("/api/restart", {})
    assert code == 200
    wait_for_restart(provisioned_device.dut, 60)
    rebooted = boot_device(
        flash=provisioned_device.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(rebooted)
    assert _led_role(rebooted, led_id) == "off"

    # Restore the status role and prove the indicator returns.
    code, body = rebooted.api.post_form("/api/settings/led", {"id": led_id, "role": "status"})
    assert code == 200, f"LED status restore was answered with HTTP {code}: {body[:200]!r}"
    assert _led_role(rebooted, led_id) == "status"
    code, body = rebooted.api.fetch("/api/status")
    assert json.loads(body)["indicator"]["available"] is True


def test_button_action_assignment_persists_and_is_reversible(
    provisioned_device: EmulatedDevice, boot_device: Callable[..., EmulatedDevice]
) -> None:
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    buttons = json.loads(body)["capabilities"]["buttons"]
    spare = next((button for button in buttons if button["default_action"] == "none"), None)
    if spare is None:
        pytest.skip("the emulated board advertises no unassigned button")
    button_id = spare["id"]

    # An unknown button id is a bad request, not a silent no-op.
    code, body = provisioned_device.api.post_form("/api/settings/button", {"id": "no-such-button", "action": "restart"})
    assert code == 400, f"unknown button id was answered with HTTP {code}: {body[:200]!r}"

    code, body = provisioned_device.api.post_form("/api/settings/button", {"id": button_id, "action": "toggle_stream"})
    assert code == 200, f"button assignment was answered with HTTP {code}: {body[:200]!r}"
    assert _button_action(provisioned_device, button_id) == "toggle_stream"

    # The assignment lives in NVS, not just memory: it survives a reboot.
    code, _ = provisioned_device.api.post_form("/api/restart", {})
    assert code == 200
    wait_for_restart(provisioned_device.dut, 60)
    rebooted = boot_device(
        flash=provisioned_device.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(rebooted)
    assert _button_action(rebooted, button_id) == "toggle_stream"

    # Restore the descriptor default.
    code, body = rebooted.api.post_form("/api/settings/button", {"id": button_id, "action": "none"})
    assert code == 200, f"button restore was answered with HTTP {code}: {body[:200]!r}"
    assert _button_action(rebooted, button_id) == "none"


def test_stream_pause_is_unavailable_without_audio_capture(
    provisioned_device: EmulatedDevice,
) -> None:
    # Emulation runs no capture task, so there is nothing to pause; the
    # endpoint must fail closed instead of acknowledging a pause it cannot
    # perform, and status keeps reporting streaming as enabled.
    code, body = provisioned_device.api.post_form("/api/stream", {"enabled": "false"})
    assert code == 503, f"stream pause was answered with HTTP {code}: {body[:200]!r}"
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    assert json.loads(body)["stream"]["enabled"] is True


def test_factory_reset_returns_to_setup_and_keeps_the_setup_password(
    provisioned_device: EmulatedDevice, boot_device: Callable[..., EmulatedDevice]
) -> None:
    credentials = (WIFI_PASSWORD.encode(), ADMIN_KEY.encode())
    stored = _partition_bytes(provisioned_device.flash, _NVS)
    assert all(credential in stored for credential in credentials), "commissioning left no credential to erase"
    # A crash dump copies task memory, so reset must erase whatever the
    # partition holds. Seed it while the emulator is down.
    provisioned_device.dut.qemu.terminate()
    with provisioned_device.flash.open("r+b") as image:
        image.seek(_COREDUMP[0])
        image.write(b"\xa5" * _COREDUMP[1])
    device = boot_device(
        flash=provisioned_device.flash, admin_key=ADMIN_KEY, until=("StreamLine provisioned", CONSOLE_READY)
    )
    _expect_api_up(device)

    code, body = device.api.post_form("/api/factory-reset", {})
    assert code == 200, f"factory reset was answered with HTTP {code}: {body[:200]!r}"
    acknowledgement = json.loads(body)
    code, _ = device.api.post_form("/api/settings/name", {"name": "must-not-survive"})
    assert code == 503, "writes must stop as soon as reset commits"
    assert acknowledgement["rebooting"] is True
    # The response repeats the commissioning credentials — their only
    # appearance in the API.
    password = acknowledgement["setup_network"]["password"]
    # The generated shape: four dash-joined groups from the unambiguous
    # alphabet, inside WPA2-Personal's 8..=63 passphrase bounds.
    assert re.fullmatch(r"([a-km-np-z2-9]{4}-){3}[a-km-np-z2-9]{4}", password)

    wait_for_restart(device.dut, 60)
    stored = _partition_bytes(device.flash, _NVS)
    assert not any(credential in stored for credential in credentials), "a credential survived reset in flash"
    seeded = b"\xa5" * 32 in _partition_bytes(device.flash, _COREDUMP)
    assert not seeded, "reset left the crash dump partition"
    wiped = boot_device(flash=device.flash, until=("setup console started", CONSOLE_READY))
    _expect_api_up(wiped)
    assert _mode(wiped) == "setup"
    # The password is device identity: a second reset answers with the same
    # credential, so a pre-flashed unit's label stays true across resets.
    code, body = wiped.api.post_form("/api/factory-reset", {})
    assert code == 200, f"factory reset on the wiped device answered HTTP {code}"
    assert json.loads(body)["setup_network"]["password"] == password


@pytest.fixture
def served_ota_image() -> Iterator[ServedOtaImage]:
    """Serve signed and invalid OTA images through guest-reachable HTTP URLs."""
    payload = Path("/ota.bin").read_bytes()
    digest = hashlib.sha256(payload).hexdigest()
    forged = _forge_signature(payload)
    forged_digest = hashlib.sha256(forged).hexdigest()
    failure = Path("/failure.bin").read_bytes()

    stall_started = threading.Event()
    release_stall = threading.Event()
    # The redirect target, known once the server has bound its port and read
    # by the handler only at request time.
    asset_url = ""

    peer_ports: dict[str, int] = {}

    class OtaImageHandler(http.server.BaseHTTPRequestHandler):
        # Keep-alive, as GitHub serves it, so a same-host redirect can reuse
        # the connection.
        protocol_version = "HTTP/1.1"

        def do_GET(self) -> None:
            path = self.path.partition("?")[0]
            peer_ports[path] = self.client_address[1]
            if path == "/unavailable.bin":
                self.send_error(503)
                return
            if path == "/release/streamline-qemu-ota.bin":
                # GitHub's `releases/latest/download/` answers with a redirect
                # to the asset host; installs must follow it. The target is
                # the fixture's own, never built from request input, which no
                # response header may carry.
                self.send_response(302)
                self.send_header("Location", asset_url)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            body = {"/forged.bin": forged, "/management-failure.bin": failure}.get(path, payload)
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            if path == "/stalled.bin":
                try:
                    self.wfile.write(payload[:4096])
                    self.wfile.flush()
                    stall_started.set()
                    # A byte a second stays inside the device's read timeout,
                    # so the download stalls without failing.
                    sent = 4096
                    deadline = time.monotonic() + 60
                    while not release_stall.wait(timeout=1.0) and time.monotonic() < deadline:
                        self.wfile.write(payload[sent : sent + 1])
                        self.wfile.flush()
                        sent += 1
                    self.wfile.write(payload[sent:])
                except BrokenPipeError, ConnectionResetError:
                    pass
                return
            self.wfile.write(body)

        def log_message(self, format: str, *args: object) -> None:
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), OtaImageHandler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://{_SLIRP_HOST_ALIAS}:{server.server_address[1]}"
    query = f"?token={_OTA_URL_CANARY}"
    # Carrying the canary across the hop keeps the privacy assertions covering
    # the URL the device actually downloads from.
    asset_url = f"{base}/streamline-qemu-ota.bin{query}"
    try:
        yield ServedOtaImage(
            # The canonical URL redirects like a GitHub release asset, so every
            # install that uses it also proves redirect-following.
            download_url=f"{base}/release/streamline-qemu-ota.bin{query}",
            unavailable_url=f"{base}/unavailable.bin{query}",
            stalled_url=f"{base}/stalled.bin{query}",
            forged_url=f"{base}/forged.bin{query}",
            sha256=digest,
            forged_sha256=forged_digest,
            management_failure_url=f"{base}/management-failure.bin",
            management_failure_sha256=hashlib.sha256(failure).hexdigest(),
            stall_started=stall_started,
            release_stall=release_stall,
            peer_ports=peer_ports,
        )
    finally:
        release_stall.set()
        server.shutdown()


def test_ota_install_and_rollback_each_boot_the_other_slot(
    provisioned_device: EmulatedDevice,
    boot_device: Callable[..., EmulatedDevice],
    served_ota_image: ServedOtaImage,
) -> None:
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    before = json.loads(body)
    assert before["ota"]["last_result"] == "none", before["ota"]
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.download_url, "sha256": served_ota_image.sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"

    # The device downloads through the emulated network, writes the inactive
    # slot, and reboots — which under -no-reboot ends the QEMU process.
    wait_for_restart(provisioned_device.dut, 180)
    _assert_ota_url_absent_from_serial(provisioned_device)
    ports = served_ota_image.peer_ports
    assert ports["/release/streamline-qemu-ota.bin"] == ports["/streamline-qemu-ota.bin"], (
        "the same-host redirect opened a second connection"
    )

    updated = boot_device(
        flash=provisioned_device.flash,
        admin_key=ADMIN_KEY,
        until=(f"Loaded app from partition at offset {_OTA_1_OFFSET}", "StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(updated)
    assert _mode(updated) == "provisioned"
    status = _assert_ota_url_private(updated)
    assert "installed custom image" in status["diagnostics"]["last_ota"]
    assert status["ota"]["last_result"] == "installed", status["ota"]
    assert status["system"]["boot"] != before["system"]["boot"], "a restart kept its boot id"
    assert status["ota"]["running_slot"] == "ota_1" != before["ota"]["running_slot"], status["ota"]

    code, body = updated.api.post_form("/api/restart", {})
    assert code == 200, f"restart returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(updated.dut, 60)
    confirmed = boot_device(
        flash=updated.flash,
        admin_key=ADMIN_KEY,
        until=(f"Loaded app from partition at offset {_OTA_1_OFFSET}", CONSOLE_READY),
    )
    _expect_api_up(confirmed)
    ota = _ota(confirmed)
    assert ota["running_slot"] == "ota_1", "a restart changed the slot"
    assert ota["rollback_version"] == before["firmware_version"], ota

    code, body = confirmed.api.post_form("/api/ota/rollback", {})
    assert code == 200, f"rollback returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(confirmed.dut, 60)
    rolled_back = boot_device(
        flash=confirmed.flash,
        admin_key=ADMIN_KEY,
        until=("Loaded app from partition at offset 0x20000", CONSOLE_READY),
    )
    _expect_api_up(rolled_back)
    ota = _ota(rolled_back)
    assert ota["running_slot"] == before["ota"]["running_slot"], ota
    assert ota["last_result"] == "rolled-back", ota


def test_commissioning_an_updated_setup_device_keeps_the_new_slot(
    boot_device: Callable[..., EmulatedDevice],
    served_ota_image: ServedOtaImage,
) -> None:
    # An update that leaves a device unconfigured boots into setup, where the
    # image stays unconfirmed; the commissioning reboot must not roll it back.
    setup = boot_device(until=("setup console started", CONSOLE_READY))
    _expect_api_up(setup)
    code, body = setup.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.download_url, "sha256": served_ota_image.sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"
    wait_for_restart(setup.dut, 180)

    updated = boot_device(
        flash=setup.flash,
        until=(f"Loaded app from partition at offset {_OTA_1_OFFSET}", "setup console started", CONSOLE_READY),
    )
    _expect_api_up(updated)
    code, body = updated.api.post_form(
        "/api/settings/wifi",
        {"ssid": "qemu-smoke-lab", "password": WIFI_PASSWORD, "admin_key": ADMIN_KEY},
    )
    assert code == 200, f"commissioning write returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(updated.dut, 60)

    commissioned = boot_device(
        flash=updated.flash,
        admin_key=ADMIN_KEY,
        until=(f"Loaded app from partition at offset {_OTA_1_OFFSET}", "StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(commissioned)


def test_failed_management_startup_reboots_and_rolls_back_with_diagnostics(
    provisioned_device: EmulatedDevice,
    boot_device: Callable[..., EmulatedDevice],
    served_ota_image: ServedOtaImage,
) -> None:
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.management_failure_url, "sha256": served_ota_image.management_failure_sha256},
    )
    assert code == 202, f"OTA returned HTTP {code}: {body[:200]!r}"
    wait_for_restart(provisioned_device.dut, 180)

    failed = boot_device(flash=provisioned_device.flash, admin_key=ADMIN_KEY)
    expect_marker(failed.dut, f"Loaded app from partition at offset {_OTA_1_OFFSET}")
    expect_marker(failed.dut, "firmware startup failed:")
    wait_for_restart(failed.dut, 30)

    recovered = boot_device(
        flash=failed.flash,
        admin_key=ADMIN_KEY,
        until=("Loaded app from partition at offset 0x20000", CONSOLE_READY),
    )
    _expect_api_up(recovered)
    code, body = recovered.api.fetch("/api/status")
    assert code == 200
    status = json.loads(body)
    diagnostic = status["diagnostics"]["last_ota"]
    assert "management startup failed" in diagnostic
    assert "returned HTTP 404" in diagnostic
    assert status["ota"]["last_result"] == "rolled-back", status["ota"]


def test_ota_rejects_a_mismatched_checksum_and_keeps_the_running_slot(
    provisioned_device: EmulatedDevice,
    served_ota_image: ServedOtaImage,
) -> None:
    # Pin the real image to a digest it cannot match. The device accepts the
    # trigger, downloads, hashes, and must reject the payload the checksum does
    # not vouch for — the guarantee that makes an unverified image unbootable.
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.download_url, "sha256": "0" * 64},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"

    ota = _wait_for_ota_phase(provisioned_device, "failed", timeout=180)
    assert "checksum" in ota["message"].lower(), f"failed for the wrong reason: {ota['message']!r}"
    assert ota["last_result"] == "failed", ota

    # A rejected install never switches slots, so the device stays on the image
    # it booted, still serving its API rather than rebooting into a bad slot.
    assert _mode(provisioned_device) == "provisioned"
    _assert_ota_url_private(provisioned_device)
    _assert_ota_url_absent_from_serial(provisioned_device)


def test_ota_rejects_a_forged_signature_and_keeps_the_running_slot(
    provisioned_device: EmulatedDevice,
    served_ota_image: ServedOtaImage,
) -> None:
    # The forged image's SHA-256 matches the caller's digest, so it clears the
    # integrity check, but a byte inside its RSA signature block is corrupted.
    # esp_ota must verify the vendor signature and refuse firmware the device's
    # key did not sign — the authenticity guarantee, distinct from the checksum.
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.forged_url, "sha256": served_ota_image.forged_sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"

    ota = _wait_for_ota_phase(provisioned_device, "failed", timeout=180)
    assert "signature" in ota["message"].lower(), f"failed for the wrong reason: {ota['message']!r}"

    # A rejected install never switches slots, so the device stays on the signed
    # image it booted, still serving its API rather than rebooting into a bad one.
    assert _mode(provisioned_device) == "provisioned"
    _assert_ota_url_private(provisioned_device)
    _assert_ota_url_absent_from_serial(provisioned_device)


def test_ota_http_failure_keeps_the_custom_url_private(
    provisioned_device: EmulatedDevice,
    served_ota_image: ServedOtaImage,
) -> None:
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.unavailable_url, "sha256": served_ota_image.sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"

    ota = _wait_for_ota_phase(provisioned_device, "failed", timeout=60)
    assert "HTTP 503" in ota["message"], ota
    _assert_ota_url_private(provisioned_device)
    _assert_ota_url_absent_from_serial(provisioned_device)
    code, body = provisioned_device.api.fetch("/api/logs")
    assert code == 200
    assert _OTA_URL_CANARY.encode() not in body, "custom OTA query leaked through captured logs"
    assert "OTA update failed:" in json.loads(body)["current"]["text"]


def test_ota_interruption_persists_only_a_redacted_recovery_note(
    provisioned_device: EmulatedDevice,
    boot_device: Callable[..., EmulatedDevice],
    served_ota_image: ServedOtaImage,
) -> None:
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.stalled_url, "sha256": served_ota_image.sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"
    assert served_ota_image.stall_started.wait(timeout=30), "device did not start the stalled download"
    _wait_for_ota_phase(provisioned_device, "downloading", timeout=30)
    _assert_ota_url_private(provisioned_device)

    provisioned_device.dut.qemu.terminate()
    served_ota_image.release_stall.set()
    _assert_ota_url_absent_from_serial(provisioned_device)

    rebooted = boot_device(
        flash=provisioned_device.flash,
        admin_key=ADMIN_KEY,
        until=("StreamLine provisioned", CONSOLE_READY),
    )
    _expect_api_up(rebooted)
    status = _assert_ota_url_private(rebooted)
    assert "installing custom image (did not finish)" in status["diagnostics"]["last_ota"]
    assert status["ota"]["last_result"] == "failed", status["ota"]


def test_an_active_update_refuses_restarts_before_they_change_anything(
    provisioned_device: EmulatedDevice,
    served_ota_image: ServedOtaImage,
) -> None:
    code, body = provisioned_device.api.post_form(
        "/api/ota/update",
        {"url": served_ota_image.stalled_url, "sha256": served_ota_image.sha256},
    )
    assert code == 202, f"OTA start was answered with HTTP {code}: {body[:200]!r}"
    assert served_ota_image.stall_started.wait(timeout=30), "device did not start the stalled download"
    _wait_for_ota_phase(provisioned_device, "downloading", timeout=30)

    # Empty forms would fail validation, so a 409 proves the route table
    # refused before any handler ran.
    for path in (
        "/api/restart",
        "/api/factory-reset",
        "/api/ota/rollback",
        "/api/settings/target",
        "/api/settings/wifi",
    ):
        code, body = provisioned_device.api.post_form(path, {})
        assert code == 409, f"{path} during an update answered HTTP {code}: {body[:200]!r}"
        assert b"firmware update or check is in progress" in body, body[:200]
    code, body = provisioned_device.api.post_form("/api/settings/name", {"name": "during-update"})
    assert code == 200, f"a write that cannot restart answered HTTP {code}: {body[:200]!r}"
    _wait_for_ota_phase(provisioned_device, "downloading", timeout=10)
    assert _mode(provisioned_device) == "provisioned"


def test_provisioned_device_reports_the_unemulated_codec_as_a_blocking_fault(
    provisioned_device: EmulatedDevice,
) -> None:
    # Emulation brings up no audio codec, which the boot flow reports as an audio
    # failure. That fact must reach the health verdict as a blocking codec fault,
    # proving boot facts flow into /api/health and drive its 503 status code.
    code, body = provisioned_device.api.fetch("/api/health")
    assert code == 503, f"health was answered with HTTP {code}"
    health = json.loads(body)
    assert health["status"] == "blocking", health
    codec = next((check for check in health["checks"] if check["id"] == "codec"), None)
    assert codec is not None and codec["status"] == "fail", health["checks"]

    # The console reads the same verdict from /api/status.
    code, body = provisioned_device.api.fetch("/api/status")
    assert code == 200
    assert json.loads(body)["health"]["status"] == "blocking"
