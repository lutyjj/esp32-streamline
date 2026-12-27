"""Settings and controls of an emulated device that is set up."""

import dataclasses
import json
import time
from concurrent.futures import ThreadPoolExecutor

from conftest import PROVISIONED, BootDevice
from emulator import Emulator

_REQUIRED_BOARD_FIELDS = ("codec", "pins", "input_lines", "input_gain_max", "adc_atten_max_db")


def _compact(value: object) -> str:
    return json.dumps(value, separators=(",", ":"))


def test_only_the_admin_key_changes_a_setting(provisioned_device: Emulator) -> None:
    device = provisioned_device.api
    for key in (None, "wrong-key-entirely"):
        dataclasses.replace(device, admin_key=key).post("/api/settings/name", {"name": "intruder"}, status=401)
    device.post("/api/settings/name", {"name": "renamed"})
    assert device.get("/api/settings").json()["device_name"] == "renamed"


def test_profiles_survive_more_changes_than_the_storage_holds(
    provisioned_device: Emulator, boot_device: BootDevice
) -> None:
    device = provisioned_device.api
    settings = device.get("/api/settings").json()
    audio = {key: settings[key] for key in ("input_line", "input_gain", "adc_attenuation_db")}
    catalog = device.get("/api/audio-profiles").json()
    catalog["profiles"] = [{"id": f"{index}" + "x" * 31, "name": "🎵" * 32, "audio": audio} for index in range(8)]
    # Together larger than the partition, so its pages are erased and used again.
    for change in range(12):
        catalog["profiles"][0]["name"] = f"{change}" + "🎵" * 30
        device.post("/api/settings/audio-profiles", {"catalog": json.dumps(catalog, ensure_ascii=False)})
    provisioned_device.stop()

    restarted = boot_device(PROVISIONED, flash=provisioned_device.flash)
    assert restarted.api.get("/api/audio-profiles").json() == catalog
    restarted.api.post("/api/unlock")


def test_a_board_that_the_storage_cannot_hold_is_refused(provisioned_device: Emulator) -> None:
    device = provisioned_device.api
    boards = device.get("/api/boards").json()
    # The device adds the fields left out here, so it stores more than it receives.
    board = {key: boards["selected_board"][key] for key in _REQUIRED_BOARD_FIELDS} | {"id": "large", "name": ""}
    board["name"] = '"' * ((3072 - len(_compact(board))) // 2)
    refusal = device.post("/api/settings/board", {"descriptor": _compact(board)}, status=400)
    assert "storage" in refusal.json()["error"]
    assert device.get("/api/boards").json() == boards


def test_the_role_of_a_led_survives_a_restart(provisioned_device: Emulator, boot_device: BootDevice) -> None:
    def role_and_indicator(device: Emulator) -> tuple[str, bool]:
        [role] = [led["role"] for led in device.api.get("/api/settings").json()["led_roles"] if led["id"] == status_led]
        return role, device.api.get("/api/status").json()["indicator"]["available"]

    leds = provisioned_device.api.get("/api/status").json()["capabilities"]["leds"]
    [status_led] = [led["id"] for led in leds if led["default_role"] == "status"]
    provisioned_device.api.post("/api/settings/led", {"id": "no-such-led", "role": "on"}, status=400)
    provisioned_device.api.post("/api/settings/led", {"id": status_led, "role": "off"})
    assert role_and_indicator(provisioned_device) == ("off", False)

    provisioned_device.api.post("/api/restart")
    provisioned_device.wait_for_restart()
    restarted = boot_device(PROVISIONED, flash=provisioned_device.flash)
    assert role_and_indicator(restarted) == ("off", False)
    restarted.api.post("/api/settings/led", {"id": status_led, "role": "status"})
    assert role_and_indicator(restarted) == ("status", True)


def test_the_action_of_a_button_survives_a_restart(provisioned_device: Emulator, boot_device: BootDevice) -> None:
    def action(device: Emulator) -> object:
        [action] = [
            button["action"]
            for button in device.api.get("/api/settings").json()["button_actions"]
            if button["id"] == spare
        ]
        return action

    buttons = provisioned_device.api.get("/api/status").json()["capabilities"]["buttons"]
    spare = next(button["id"] for button in buttons if button["default_action"] == "none")
    provisioned_device.api.post("/api/settings/button", {"id": "no-such-button", "action": "restart"}, status=400)
    provisioned_device.api.post("/api/settings/button", {"id": spare, "action": "toggle_stream"})
    assert action(provisioned_device) == "toggle_stream"

    provisioned_device.api.post("/api/restart")
    provisioned_device.wait_for_restart()
    restarted = boot_device(PROVISIONED, flash=provisioned_device.flash)
    assert action(restarted) == "toggle_stream"
    restarted.api.post("/api/settings/button", {"id": spare, "action": "none"})
    assert action(restarted) == "none"


# The emulator has no codec, so the device neither captures audio nor plays it.


def test_a_local_output_that_cannot_start_keeps_its_setting_and_states_the_fault(provisioned_device: Emulator) -> None:
    device = provisioned_device.api
    device.post("/api/settings/analog-passthrough", {"enabled": "true"}, status=503)
    output = device.get("/api/status").json()["analog_passthrough"]
    assert (output["enabled"], output["active"]) == (True, False), output
    assert output["fault"], output

    device.post("/api/settings/analog-passthrough", {"enabled": "false"})
    output = device.get("/api/status").json()["analog_passthrough"]
    assert output == {"enabled": False, "active": False, "fault": None}


def test_a_device_that_captures_nothing_refuses_a_pause(provisioned_device: Emulator) -> None:
    provisioned_device.api.post("/api/stream", {"enabled": "false"}, status=503)
    assert provisioned_device.api.get("/api/status").json()["stream"]["enabled"] is True


def test_requests_for_bridges_at_the_same_time_share_one_search(provisioned_device: Emulator) -> None:
    started = time.monotonic()
    with ThreadPoolExecutor() as clients:
        answers = [clients.submit(provisioned_device.api.get, "/api/bridges") for _ in range(2)]
    # The emulated network has no multicast, so no bridge answers.
    assert [answer.result().json() for answer in answers] == [{"bridges": []}] * 2
    # One search takes three seconds.
    assert time.monotonic() - started < 6
