import json
import socket
import threading
from pathlib import Path
from unittest.mock import patch

import pytest
from zeroconf import EventLoopBlocked, IPVersion, ServiceBrowser, ServiceInfo, ServiceListener, Zeroconf

import streamline_bridge.discovery as discovery
from streamline_bridge.discovery import (
    SERVICE_TYPE,
    BridgeAdvertisement,
    advertise,
    dialable_address,
    service_info,
)
from streamline_bridge.settings import MAX_BRIDGE_NAME_BYTES

LOOPBACK = "127.0.0.1"
NAME = "StreamLine Bridge"


def resolve(name: str) -> ServiceInfo | None:
    """Resolve one instance the way a device does: PTR, SRV, TXT, and A from the wire."""
    browser = Zeroconf(interfaces=[LOOPBACK], ip_version=IPVersion.V4Only)
    try:
        info = ServiceInfo(SERVICE_TYPE, name)
        return info if info.request(browser, 3000) else None
    finally:
        browser.close()


def registered(name: str = NAME) -> BridgeAdvertisement:
    """Advertise on loopback, which `advertise` itself never offers devices."""
    advertisement = BridgeAdvertisement.register(service_info(name, LOOPBACK, 39000, 8088))
    assert advertisement is not None
    return advertisement


def test_advertisement_matches_the_machine_readable_discovery_contract() -> None:
    contract = json.loads((Path(__file__).parents[2] / "docs/bridge-discovery.json").read_text(encoding="utf-8"))
    info = service_info(NAME, "192.0.2.20", 39000, 8088)

    assert f"{contract['service_type']}.local." == SERVICE_TYPE
    assert list(info.decoded_properties) == contract["txt_keys"]
    assert info.decoded_properties["txtvers"] == contract["txtvers"]


def test_a_specific_ipv4_bind_is_the_address_devices_dial() -> None:
    assert dialable_address("192.0.2.20") == "192.0.2.20"


def test_an_unspecified_bind_offers_the_default_route_address() -> None:
    with patch.object(discovery, "default_route_address", return_value="192.0.2.21"):
        assert dialable_address("0.0.0.0") == "192.0.2.21"


@pytest.mark.parametrize("bind", ["127.0.0.1", "bridge.example"])
def test_a_bind_that_a_device_cannot_dial_is_not_advertised(bind: str) -> None:
    assert dialable_address(bind) is None


def test_a_host_without_a_route_or_sockets_is_not_advertised() -> None:
    with patch.object(discovery, "default_route_address", return_value=None):
        assert advertise(NAME, "0.0.0.0", 39000, "0.0.0.0", 8088) is None
    with patch.object(socket, "socket", side_effect=OSError("too many open files")):
        assert discovery.default_route_address() is None


@pytest.mark.parametrize(
    ("http_bind", "expected"),
    [("0.0.0.0", "8088"), ("192.0.2.20", "8088"), ("127.0.0.1", None), ("192.0.2.99", None)],
)
def test_the_console_port_rides_along_only_where_http_listens(http_bind: str, expected: str | None) -> None:
    with patch.object(BridgeAdvertisement, "register", return_value=None) as register:
        advertise(NAME, "192.0.2.20", 39000, http_bind, 8088)
    info: ServiceInfo = register.call_args.args[0]
    assert info.decoded_properties.get("http_port") == expected


def test_a_resolver_reads_the_name_ports_and_address() -> None:
    advertisement = registered("Living room")
    try:
        info = resolve(f"Living room.{SERVICE_TYPE}")
    finally:
        advertisement.close()

    assert info is not None
    assert info.port == 39000
    assert info.parsed_addresses() == [LOOPBACK]
    assert info.decoded_properties == {"txtvers": "1", "http_port": "8088"}


def test_closing_tells_resolvers_the_bridge_is_gone() -> None:
    added, removed = threading.Event(), threading.Event()

    class Listener(ServiceListener):
        def add_service(self, zc: Zeroconf, type_: str, name: str) -> None:
            added.set()

        def remove_service(self, zc: Zeroconf, type_: str, name: str) -> None:
            removed.set()

        def update_service(self, zc: Zeroconf, type_: str, name: str) -> None:
            pass

    browser = Zeroconf(interfaces=[LOOPBACK], ip_version=IPVersion.V4Only)
    try:
        ServiceBrowser(browser, SERVICE_TYPE, Listener())
        advertisement = registered()
        assert added.wait(5)
        advertisement.close()
        assert removed.wait(5)
    finally:
        browser.close()


def test_a_network_without_multicast_leaves_the_bridge_unannounced(caplog: pytest.LogCaptureFixture) -> None:
    with patch.object(discovery, "Zeroconf", side_effect=OSError("no multicast")):
        assert BridgeAdvertisement.register(service_info(NAME, "192.0.2.20", 39000, 8088)) is None
    assert discovery.logger.name in [record.name for record in caplog.records]


def test_a_blocked_loop_leaves_the_bridge_unannounced(caplog: pytest.LogCaptureFixture) -> None:
    created: list[Zeroconf] = []

    def recorded(interfaces: list[str], ip_version: IPVersion) -> Zeroconf:
        created.append(Zeroconf(interfaces=interfaces, ip_version=ip_version))
        return created[-1]

    try:
        with (
            patch.object(discovery, "Zeroconf", side_effect=recorded),
            patch.object(Zeroconf, "register_service", side_effect=EventLoopBlocked()),
            patch.object(Zeroconf, "close", side_effect=EventLoopBlocked()),
        ):
            assert BridgeAdvertisement.register(service_info(NAME, LOOPBACK, 39000, 8088)) is None
    finally:
        for instance in created:
            instance.close()
    assert len(created) == 1
    assert created[0].done
    assert discovery.logger.name in [record.name for record in caplog.records]


def test_the_longest_name_stays_one_label_after_a_conflict_rename() -> None:
    renamed = "é" * (MAX_BRIDGE_NAME_BYTES // 2) + "-99"

    registered(renamed).close()


def test_a_failed_goodbye_does_not_escape_shutdown(caplog: pytest.LogCaptureFixture) -> None:
    advertisement = registered()
    with patch.object(Zeroconf, "close", side_effect=EventLoopBlocked()):
        advertisement.close()
    assert discovery.logger.name in [record.name for record in caplog.records]
    advertisement.close()
