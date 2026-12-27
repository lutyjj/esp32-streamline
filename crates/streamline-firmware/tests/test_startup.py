"""What an emulated device does from reset until its console answers."""

import itertools
import re
import socket
import threading
from urllib.parse import urlsplit

from conftest import CONSOLE_READY, SETUP, BootDevice
from emulator import Emulator


def test_a_new_device_starts_its_setup_console(boot_device: BootDevice) -> None:
    device = boot_device("using board descriptor '", "emulated ethernet up", SETUP)
    assert device.api.get("/api/status").json()["mode"] == "setup"


def test_connections_during_startup_find_every_route(
    boot_device: BootDevice, api_methods: dict[str, frozenset[str]]
) -> None:
    device = boot_device()
    address = urlsplit(device.api.base_url)
    started = threading.Event()

    # A GET of a path that takes only POST is refused before its handler runs.
    def connect_and_close(offset: int) -> None:
        for path in itertools.islice(itertools.cycle(sorted(api_methods)), offset, None):
            if started.wait(0.01):
                return
            try:
                with socket.create_connection((address.hostname, address.port), timeout=0.2) as connection:
                    connection.sendall(f"GET {path} HTTP/1.1\r\nHost: device\r\nConnection: close\r\n\r\n".encode())
            except OSError:
                pass

    clients = [threading.Thread(target=connect_and_close, args=(offset,)) for offset in range(4)]
    for client in clients:
        client.start()
    try:
        device.expect("management listener initialized")
        startup = device.expect(CONSOLE_READY)
    finally:
        started.set()
        for client in clients:
            client.join()
    missed = re.findall(rb"URI '[^']*' not found", startup)
    assert not missed, f"requests came before their routes: {missed}"
    device.wait_until_ready()


def test_a_codec_that_does_not_start_is_a_blocking_fault(provisioned_device: Emulator) -> None:
    # The emulator has no codec.
    health = provisioned_device.api.get("/api/health", status=503).json()
    assert health["status"] == "blocking", health
    [codec] = [check for check in health["checks"] if check["id"] == "codec"]
    assert codec["status"] == "fail", codec
    assert provisioned_device.api.get("/api/status").json()["health"]["status"] == "blocking"
