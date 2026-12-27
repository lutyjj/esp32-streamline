"""The API that every device answers, emulated or real.

A test that takes `device_api` only reads. One that takes `authed_device_api` has the
admin key and changes nothing that lasts, so both are safe on a device in use.
"""

import contextlib
import dataclasses
import http.client
import re
import socket
import struct
from typing import Any
from urllib.parse import urlsplit

import pytest
import requests
from device_api import REQUEST_TIMEOUT, DeviceApi

_MODES = ("setup", "recovery", "provisioned")
_LED_ROLES = ("off", "on", "status")
_BUTTON_ACTIONS = (
    "none",
    "toggle_stream",
    "cycle_input",
    "gain_up",
    "gain_down",
    "attenuation_up",
    "attenuation_down",
    "restart",
    "factory_reset",
)


def test_the_device_serves_its_contract(device_api: DeviceApi) -> None:
    assert "openapi" in device_api.get("/api/openapi.json").json()


def test_the_boot_log_never_states_a_password_length(authed_device_api: DeviceApi) -> None:
    current = _current_log(authed_device_api)
    if current["first_sequence"] > 0:
        pytest.skip("this boot's first lines were already dropped; restart the device to check them")
    # Some ESP-IDF Wi-Fi warnings quote a password's length, so the failure
    # message leaves the match out.
    states_a_length = re.search(r"(?i)password length is [1-9]", current["text"]) is not None
    assert not states_a_length, "a line of this boot's log states a password's length"


def test_unrouted_requests_find_no_handler(device_api: DeviceApi, api_methods: dict[str, frozenset[str]]) -> None:
    unknown = "/api/no-such-endpoint"
    assert unknown not in api_methods
    post_only = min(path for path, methods in api_methods.items() if methods == {"post"})
    get_only = min(path for path, methods in api_methods.items() if methods == {"get"})
    on_the_setup_network = device_api.get("/api/status").json()["mode"] != "provisioned"
    device_api.get(unknown, status=303 if on_the_setup_network else 404)
    device_api.post(unknown, status=404)
    device_api.get(post_only, status=405)
    device_api.post(get_only, status=405)


def test_requests_a_client_gets_wrong_leave_the_log_alone(
    authed_device_api: DeviceApi, api_methods: dict[str, frozenset[str]]
) -> None:
    # Any client on the network can send these, so none may add a line that
    # pushes the device's own diagnostics out of its log.
    stranger = dataclasses.replace(authed_device_api, admin_key=None)
    post_only = min(path for path, methods in api_methods.items() if methods == {"post"})
    before = _current_log(authed_device_api)
    for probe in range(5):
        stranger.get(f"/api/no-such-endpoint?probe={probe}", status=404)
        stranger.post("/api/no-such-endpoint", status=404)
        stranger.get(post_only, status=405)
        stranger.get("/" + "u" * 1024, status=414)
        response = requests.get(
            authed_device_api.base_url + "/api/status", headers={"X-Probe": "h" * 2048}, timeout=REQUEST_TIMEOUT
        )
        assert response.status_code == 431
        _drop_mid_response(authed_device_api.base_url, "/")
    after = _current_log(authed_device_api)
    assert after["boot"] == before["boot"], "the device restarted during the probes"
    first_new = before["first_sequence"] + len(before["text"].splitlines())
    added = [
        line
        for sequence, line in enumerate(after["text"].splitlines(), start=after["first_sequence"])
        if sequence >= first_new
    ]
    assert not [line for line in added if re.search(r"\bhttpd_(uri|txrx|parse)\b|esp_idf_svc::http::server", line)], (
        added
    )


def _drop_mid_response(base_url: str, path: str) -> None:
    """Request `path`, then reset the connection before the response ends."""
    address = urlsplit(base_url)
    server = (str(address.hostname), int(address.port or 80))
    with socket.create_connection(server, timeout=REQUEST_TIMEOUT) as connection:
        connection.sendall(f"GET {path} HTTP/1.1\r\nHost: device\r\nAccept-Encoding: gzip\r\n\r\n".encode())
        connection.recv(1024)
        connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))


def _current_log(api: DeviceApi) -> dict[str, Any]:
    current: dict[str, Any] = api.get("/api/logs").json()["current"]
    return current


def test_a_new_connection_replaces_the_oldest_one(device_api: DeviceApi) -> None:
    # The device keeps four connections, and a browser or a monitor leaves its own open.
    address = urlsplit(device_api.base_url)
    with contextlib.ExitStack() as connections:
        for _ in range(100):
            connection = http.client.HTTPConnection(address.netloc, timeout=REQUEST_TIMEOUT)
            connections.callback(connection.close)
            connection.request("GET", "/api/health")
            connection.getresponse().read()


def test_signed_firmware_reports_its_trusted_key(device_api: DeviceApi) -> None:
    ota = device_api.get("/api/status").json()["ota"]
    assert ota["signed_updates"]
    assert re.fullmatch(r"[0-9a-f]{64}", ota["signing_key_sha256"]), ota


def test_status_reports_a_valid_mode(device_api: DeviceApi) -> None:
    status = device_api.get("/api/status").json()
    assert status["mode"] in _MODES, f"unknown mode {status['mode']!r}"
    assert isinstance(status["firmware_version"], str)
    assert status["firmware_version"]
    assert isinstance(status["system"]["boot"], int)
    assert status["ota"]["last_result"] in {"none", "failed", "installed", "rolled-back"}, status["ota"]


def test_status_names_the_boot_its_log_comes_from(authed_device_api: DeviceApi) -> None:
    boot = authed_device_api.get("/api/status").json()["system"]["boot"]
    assert authed_device_api.get("/api/logs").json()["current"]["boot"] == boot


def test_bridge_discovery_runs_only_on_the_home_network(device_api: DeviceApi, known_bridge: str | None) -> None:
    if device_api.get("/api/status").json()["mode"] != "provisioned":
        device_api.get("/api/bridges", status=503)
        return
    bridges = device_api.get("/api/bridges").json()["bridges"]
    if known_bridge:
        found = {f"{bridge['host']}:{bridge['port']}" for bridge in bridges}
        assert known_bridge in found, f"{known_bridge} is not among the discovered bridges {sorted(found)}"
    for bridge in bridges:
        assert set(bridge) == {"name", "host", "port", "http_port"}, bridge
        assert bridge["name"], bridge
        assert 0 < bridge["port"] <= 65535, bridge
        assert re.fullmatch(r"\d{1,3}(\.\d{1,3}){3}", bridge["host"]), bridge


def test_health_status_code_tracks_the_verdict(device_api: DeviceApi) -> None:
    response = device_api.request("GET", "/api/health")
    health = response.json()
    assert isinstance(health["checks"], list)
    assert response.status_code == (503 if health["status"] == "blocking" else 200), health


def test_local_output_status_matches_the_advertised_capability(device_api: DeviceApi) -> None:
    status = device_api.get("/api/status").json()
    capability = status["board"]["analog_passthrough"]
    output = status["analog_passthrough"]

    assert isinstance(output["enabled"], bool)
    assert isinstance(output["active"], bool)
    assert output["fault"] is None or isinstance(output["fault"], str)
    assert not output["active"] or output["enabled"]
    assert not output["active"] or output["fault"] is None

    if capability is None:
        assert output["enabled"] is False
        assert output["active"] is False
        return
    assert isinstance(capability["output_line"], int)
    assert capability["output_line"] > 0
    assert isinstance(capability["label"], str)
    assert capability["label"]


def test_leds_and_their_roles_are_coherent(device_api: DeviceApi) -> None:
    # The board advertises its LEDs; settings reports an effective role for each,
    # and the indicator is available exactly when one LED renders the status role.
    status = device_api.get("/api/status").json()
    leds = status["board"]["leds"]
    assert isinstance(leds, list)

    ids = []
    for led in leds:
        assert isinstance(led["id"], str)
        assert led["id"]
        assert isinstance(led["label"], str)
        assert led["label"]
        assert isinstance(led["gpio"], int)
        assert isinstance(led["active_low"], bool)
        assert led["default_role"] in _LED_ROLES
        ids.append(led["id"])
    assert len(ids) == len(set(ids)), f"duplicate LED ids: {ids}"

    roles = device_api.get("/api/settings").json()["led_roles"]
    assert [entry["id"] for entry in roles] == ids, "led_roles must cover every capability LED in order"
    effective = {entry["id"]: entry["role"] for entry in roles}
    assert all(role in _LED_ROLES for role in effective.values()), effective

    indicator = status["indicator"]
    assert isinstance(indicator["available"], bool)
    assert indicator["available"] == any(role == "status" for role in effective.values())


def test_buttons_and_their_actions_are_coherent(device_api: DeviceApi) -> None:
    # The board advertises its buttons; settings reports an effective action
    # for each, and streaming control state rides status for every client.
    status = device_api.get("/api/status").json()
    buttons = status["board"]["buttons"]
    assert isinstance(buttons, list)

    ids = []
    for button in buttons:
        assert isinstance(button["id"], str)
        assert button["id"]
        assert isinstance(button["label"], str)
        assert button["label"]
        assert isinstance(button["gpio"], int)
        assert isinstance(button["active_low"], bool)
        assert button["default_action"] in _BUTTON_ACTIONS
        ids.append(button["id"])
    assert len(ids) == len(set(ids)), f"duplicate button ids: {ids}"
    assert isinstance(status["stream"]["enabled"], bool)

    actions = device_api.get("/api/settings").json()["button_actions"]
    assert [entry["id"] for entry in actions] == ids, "button_actions must cover every capability button in order"
    effective = {entry["id"]: entry["action"] for entry in actions}
    assert all(action in _BUTTON_ACTIONS for action in effective.values()), effective


def test_metrics_are_scriptable(device_api: DeviceApi) -> None:
    metrics = device_api.get("/api/metrics").text
    assert "# HELP" in metrics
    assert "streamline_firmware_info" in metrics


def test_unlock_accepts_the_key_and_rejects_the_rest(authed_device_api: DeviceApi) -> None:
    authed_device_api.post("/api/unlock")
    dataclasses.replace(authed_device_api, admin_key="wrong-key-entirely").post("/api/unlock", status=401)


def test_writes_challenge_with_a_sha256_digest(authed_device_api: DeviceApi) -> None:
    # The posture: the admin key never rides a request. A bare write gets the
    # RFC 7616 challenge any standard client (curl --digest, requests) answers.
    response = dataclasses.replace(authed_device_api, admin_key=None).post("/api/unlock", status=401)
    challenge = response.headers.get("WWW-Authenticate", "")
    assert challenge.startswith("Digest "), challenge
    assert 'realm="streamline"' in challenge, challenge
    assert "SHA-256" in challenge, challenge


def test_coredump_reads_stay_behind_the_admin_key(authed_device_api: DeviceApi) -> None:
    # A dump is a copy of device memory, so on a provisioned device both
    # coredump reads require the key, unlike the open reads.
    stranger = dataclasses.replace(authed_device_api, admin_key=None)
    for path in ("/api/coredump", "/api/coredump/image"):
        stranger.get(path, status=401)


def test_logs_capture_rust_records_behind_the_admin_key(authed_device_api: DeviceApi) -> None:
    stranger = dataclasses.replace(authed_device_api, admin_key=None)
    stranger.get("/api/logs", status=401)

    # Reapply the current name to emit a Rust mDNS record without changing
    # device settings. This exercises the logger registration, not just its formatter.
    settings = authed_device_api.get("/api/settings").json()
    authed_device_api.put("/api/settings/name", {"name": settings["device_name"]})
    current = authed_device_api.get("/api/logs").json()["current"]
    assert "streamline_firmware::mdns: mDNS instance name set to" in current["text"]


def test_coredump_status_names_a_coherent_state(authed_device_api: DeviceApi) -> None:
    status = authed_device_api.get("/api/coredump").json()
    assert status["present"] == (status["size_bytes"] > 0), status
    if status["present"]:
        pytest.skip("the device has a real crash dump, which this test would erase")
    authed_device_api.get("/api/coredump/image", status=404)
    authed_device_api.delete("/api/coredump")


def test_ota_refuses_an_address_that_it_cannot_use(authed_device_api: DeviceApi) -> None:
    # The latest release is for a request without an address only.
    for body in (None, {"url": ""}, {"url": "ftp://198.51.100.9/streamline.bin"}):
        authed_device_api.post("/api/ota/update", body, status=400)


def test_rollback_is_refused_when_no_slot_is_available(authed_device_api: DeviceApi) -> None:
    # Rollback must refuse when there is no valid previous slot rather than point
    # the next boot at an empty one. A device that *does* have a rollback slot
    # would reboot into the other image, so only the safe state is exercised —
    # which is exactly the guard under test.
    ota = authed_device_api.get("/api/status").json()["ota"]
    if ota["rollback_available"]:
        pytest.skip("device has a valid rollback slot; refusing to reboot it to test the guard")
    authed_device_api.post("/api/ota/rollback", status=409)


def test_invalid_wifi_credentials_leave_configuration_intact(authed_device_api: DeviceApi) -> None:
    before = authed_device_api.get("/api/settings").json()
    for body, refused in [
        ({"ssid": "x" * 33, "password": "test-password"}, "ssid"),
        ({"ssid": "é" * 17, "password": "test-password"}, "ssid"),
        ({"ssid": "test-network", "password": "x" * 65}, "password"),
        ({"ssid": "test-network", "password": "short"}, "password"),
        ({"ssid": "test-network", "password": ""}, "password"),
        ({"ssid": "test-network", "password": "abc\0defgh"}, "password"),
        ({"ssid": "test-network", "password": "test-password", "open_network": True}, "password"),
        ({"ssid": "test-network", "password": "test-password", "target_host": "my bridge"}, "target_host"),
    ]:
        refusal = authed_device_api.put("/api/settings/wifi", body, status=400).json()
        assert refusal["field"] == refused, (body, refusal)
    assert authed_device_api.get("/api/settings").json() == before
