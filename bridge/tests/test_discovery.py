import asyncio
import json
import socket
from pathlib import Path
from typing import TYPE_CHECKING
from unittest.mock import patch

import pytest
from waiting import eventually
from zeroconf import IPVersion, ServiceListener, Zeroconf
from zeroconf.asyncio import AsyncServiceBrowser, AsyncServiceInfo, AsyncZeroconf

import streamline_bridge.discovery as discovery
from streamline_bridge.discovery import (
    SERVICE_TYPE,
    advertised,
    bridge_service,
    dialable_address,
    service_info,
)
from streamline_bridge.settings import MAX_BRIDGE_NAME_BYTES

LOOPBACK = "127.0.0.1"
NAME = "StreamLine Bridge"


if TYPE_CHECKING:
    from collections.abc import AsyncIterator


class Names(ServiceListener):
    """The advertised names that a browser sees now."""

    def __init__(self) -> None:
        self.seen: set[str] = set()

    def add_service(self, zc: Zeroconf, type_: str, name: str) -> None:
        self.seen.add(name)

    def remove_service(self, zc: Zeroconf, type_: str, name: str) -> None:
        self.seen.remove(name)

    def update_service(self, zc: Zeroconf, type_: str, name: str) -> None:
        pass


@pytest.fixture
async def browser() -> AsyncIterator[AsyncZeroconf]:
    """A device's side of the discovery, on loopback, which the bridge itself never offers devices."""
    async with AsyncZeroconf(interfaces=[LOOPBACK], ip_version=IPVersion.V4Only) as zeroconf:
        yield zeroconf


@pytest.fixture
async def names(browser: AsyncZeroconf) -> AsyncIterator[set[str]]:
    listener = Names()
    subscription = AsyncServiceBrowser(browser.zeroconf, SERVICE_TYPE, listener)
    yield listener.seen
    await subscription.async_cancel()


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
        assert bridge_service(NAME, "0.0.0.0", 39000, "0.0.0.0", 8088) is None
    with patch.object(socket, "socket", side_effect=OSError("too many open files")):
        assert discovery.default_route_address() is None


@pytest.mark.parametrize(
    ("http_bind", "expected"),
    [("0.0.0.0", "8088"), ("192.0.2.20", "8088"), ("127.0.0.1", None), ("192.0.2.99", None)],
)
def test_the_console_port_rides_along_only_where_http_listens(http_bind: str, expected: str | None) -> None:
    info = bridge_service(NAME, "192.0.2.20", 39000, http_bind, 8088)

    assert info is not None
    assert info.decoded_properties.get("http_port") == expected


async def test_a_device_reads_the_name_ports_and_address(browser: AsyncZeroconf, names: set[str]) -> None:
    name = f"Living room.{SERVICE_TYPE}"
    async with advertised(service_info("Living room", LOOPBACK, 39000, 8088)):
        await eventually(lambda: name in names)
        info = AsyncServiceInfo(SERVICE_TYPE, name)
        assert await info.async_request(browser.zeroconf, 3000)

    assert info.port == 39000
    assert info.parsed_addresses() == [LOOPBACK]
    assert info.decoded_properties == {"txtvers": "1", "http_port": "8088"}


async def test_the_end_tells_devices_that_the_bridge_is_gone(names: set[str]) -> None:
    async with advertised(service_info(NAME, LOOPBACK, 39000, 8088)):
        await eventually(lambda: names)
    await eventually(lambda: not names)


async def test_the_bridge_does_not_wait_for_its_advertisement() -> None:
    async with asyncio.timeout(0.1), advertised(service_info(NAME, LOOPBACK, 39000, 8088)):
        pass


async def test_a_second_bridge_with_the_longest_name_gets_a_name_of_its_own(names: set[str]) -> None:
    name = "é" * (MAX_BRIDGE_NAME_BYTES // 2)
    async with advertised(service_info(name, LOOPBACK, 39000, 8088)):
        await eventually(lambda: names)
        async with advertised(service_info(name, LOOPBACK, 39001, 8089)):
            await eventually(lambda: names == {f"{name}.{SERVICE_TYPE}", f"{name}-2.{SERVICE_TYPE}"})


async def test_the_longest_name_has_room_for_the_suffix_of_a_conflict(names: set[str]) -> None:
    async with advertised(service_info("a" * MAX_BRIDGE_NAME_BYTES + "-99", LOOPBACK, 39000, 8088)):
        await eventually(lambda: names)


REFUSED = f"the mDNS advertisement on {LOOPBACK} failed: no multicast"


@pytest.mark.parametrize("step", ["__init__", "async_register_service"])
async def test_a_network_without_multicast_leaves_the_bridge_unadvertised(
    step: str, caplog: pytest.LogCaptureFixture
) -> None:
    with patch.object(AsyncZeroconf, step, side_effect=OSError("no multicast")):
        async with advertised(service_info(NAME, LOOPBACK, 39000, 8088)):
            await eventually(lambda: REFUSED in caplog.messages)


async def test_a_failed_goodbye_does_not_escape_shutdown(names: set[str], caplog: pytest.LogCaptureFixture) -> None:
    with patch.object(AsyncZeroconf, "async_close", autospec=True, side_effect=OSError("no multicast")) as close:
        async with advertised(service_info(NAME, LOOPBACK, 39000, 8088)):
            await eventually(lambda: names)
    assert REFUSED in caplog.messages
    await close.call_args.args[0].async_close()
