"""Setup of an emulated device, and the factory reset that returns to it."""

import json
import re
from pathlib import Path

import dns.flags
import dns.message
import dns.query
from conftest import ADMIN_KEY, PROVISIONED, SETUP, WIFI_PASSWORD, BootDevice, commission
from emulator import Emulator

# Partitions of partitions.csv, as offset and size.
_NVS = (0x9000, 0x6000)
_COREDUMP = (0x12000, 0xE000)


def _partition(flash: Path, partition: tuple[int, int]) -> bytes:
    offset, size = partition
    with flash.open("rb") as image:
        image.seek(offset)
        return image.read(size)


def test_the_setup_network_leads_every_name_and_page_to_the_console(shared_new_device: Emulator) -> None:
    def resolve(kind: str) -> list[str]:
        query = dns.message.make_query("connectivity-check.example", kind)
        reply = dns.query.udp(query, "127.0.0.1", timeout=5, port=shared_new_device.dns_port)
        assert reply.flags & dns.flags.AA, "a resolver accepts an empty answer only with authority"
        return [record.to_text() for answer in reply.answer for record in answer]

    [address] = resolve("A")
    assert resolve("AAAA") == [], "a phone goes on with the IPv4 address"

    probe = shared_new_device.api.get("/generate_204", status=303)
    assert probe.headers["Location"] == f"http://{address}/"


def test_settings_of_a_device_in_setup_wait_for_its_commissioning(boot_device: BootDevice) -> None:
    device = boot_device(SETUP)

    # A restart would lose what these staged, so none of them restarts the device.
    for path, fields in {
        "/api/settings/name": {"name": "staged-name"},
        "/api/settings/audio": {"input_line": "1", "input_gain": "0", "adc_attenuation_db": "9"},
        "/api/settings/target": {"target_host": "192.0.2.20", "target_port": "39001"},
        "/api/settings/analog-passthrough": {"enabled": "true"},
        "/api/settings/firmware": {"auto_update_schedule": "disabled"},
    }.items():
        assert device.api.post(path, fields).json() == {"ok": True}, path
    staged = {
        "device_name": "staged-name",
        "input_line": 1,
        "adc_attenuation_db": 9,
        "target_host": "192.0.2.20",
        "target_port": 39001,
        "analog_passthrough_enabled": True,
        "auto_update_schedule": "disabled",
    }
    assert device.api.get("/api/settings").json().items() >= staged.items()

    # A transport key belongs to a bridge and takes effect at a restart, so it cannot wait.
    device.api.post("/api/transport/keys/stage", status=503)

    commission(device)
    provisioned = boot_device(PROVISIONED, flash=device.flash)
    assert provisioned.api.get("/api/settings").json().items() >= staged.items()


def test_a_restart_before_commissioning_keeps_profiles_and_activates_none(boot_device: BootDevice) -> None:
    device = boot_device(SETUP)
    levels = {"input_line": 1, "input_gain": 0, "adc_attenuation_db": 9}
    profiles = [{"id": "vinyl", "name": "Vinyl", "audio": levels}]
    saved = device.api.get("/api/audio-profiles").json() | {"profiles": profiles}
    device.api.post("/api/settings/audio-profiles", {"catalog": json.dumps(saved)})
    device.api.post("/api/settings/audio-profile", {"profile_id": "vinyl"})
    assert device.api.get("/api/audio-profiles").json() == saved | {"active_profile_id": "vinyl"}

    device.api.post("/api/restart")
    device.wait_for_restart()
    restarted = boot_device(SETUP, flash=device.flash)
    assert restarted.api.get("/api/audio-profiles").json() == saved

    commission(restarted)
    provisioned = boot_device(PROVISIONED, flash=device.flash)
    assert provisioned.api.get("/api/audio-profiles").json() == saved


def test_only_an_explicit_choice_sets_up_an_open_network(boot_device: BootDevice) -> None:
    device = boot_device(SETUP)
    network = {"ssid": "qemu-open-network", "admin_key": ADMIN_KEY}
    for fields, reason in [
        # On a device that has a password, a request without one keeps it.
        (network, "needs its password"),
        (network | {"password": WIFI_PASSWORD, "open_network": "true"}, "has no password"),
    ]:
        refusal = device.api.post("/api/settings/wifi", fields, status=400).json()
        assert refusal["field"] == "password" and reason in refusal["error"], refusal
    device.api.post("/api/settings/wifi", network | {"open_network": "true"})
    device.wait_for_restart()

    provisioned = boot_device(PROVISIONED, flash=device.flash)
    settings = provisioned.api.get("/api/settings").json()
    assert (settings["ssid"], settings["open_network"]) == ("qemu-open-network", True)
    # A change from an open network to a protected one needs its password.
    refusal = provisioned.api.post("/api/settings/wifi", {"ssid": "qemu-test-network"}, status=400).json()
    assert refusal["field"] == "password", refusal


def test_a_factory_reset_erases_everything_but_the_setup_password(
    provisioned_device: Emulator, boot_device: BootDevice
) -> None:
    credentials = (WIFI_PASSWORD.encode(), ADMIN_KEY.encode())
    stored = _partition(provisioned_device.flash, _NVS)
    assert all(credential in stored for credential in credentials), "setup stored no credential to erase"
    # A crash dump has a copy of the memory, so the reset must erase that partition too.
    dump = b"\xa5" * _COREDUMP[1]
    provisioned_device.stop()
    with provisioned_device.flash.open("r+b") as image:
        image.seek(_COREDUMP[0])
        image.write(dump)
    device = boot_device(PROVISIONED, flash=provisioned_device.flash)

    reset = device.api.post("/api/factory-reset").json()
    assert reset["rebooting"] is True
    device.api.post("/api/settings/name", {"name": "too-late"}, status=503)
    password = reset["setup_network"]["password"]
    assert re.fullmatch(r"([a-km-np-z2-9]{4}-){3}[a-km-np-z2-9]{4}", password)

    device.wait_for_restart()
    stored = _partition(device.flash, _NVS)
    assert not any(credential in stored for credential in credentials), "a credential is still in flash"
    assert dump[:32] not in _partition(device.flash, _COREDUMP), "the crash dump is still in flash"
    wiped = boot_device(SETUP, flash=device.flash)
    assert wiped.api.get("/api/status").json()["mode"] == "setup"
    # The label of a device shows this password, so it never changes.
    assert wiped.api.post("/api/factory-reset").json()["setup_network"]["password"] == password
