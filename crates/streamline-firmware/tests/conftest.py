"""The device under test: an emulated one for each test, or the real one of `.env`.

`nix run .#test-firmware` runs the tests with images made for the emulator. With `--device`,
the tests of the API run on the real device, and those that erase or restart a device skip.
"""

import dataclasses
import json
import os
import shutil
from collections.abc import Callable, Generator, Iterator
from pathlib import Path
from typing import Any

import pytest
from device_api import DeviceApi
from dotenv import dotenv_values
from emulator import BOOT_TIMEOUT, Emulator, boot

# What the firmware prints when it starts without a configuration, when it starts with
# one, and when its API can answer.
SETUP = "setup console started"
PROVISIONED = "StreamLine provisioned"
CONSOLE_READY = "console ready"

# Of the shape that a device takes. Secret scanners see no entropy in it.
ADMIN_KEY = "a" * 48
WIFI_PASSWORD = "qemu-test-password"
_FLASH_SIZE = 4 * 1024 * 1024

BootDevice = Callable[..., Emulator]
# The devices that a test booted, in order.
_BOOTED = pytest.StashKey[list[Emulator]]()


def pytest_addoption(parser: pytest.Parser) -> None:
    parser.addoption("--device", action="store_true", help="test the device of .env, not an emulated one")


def pytest_configure(config: pytest.Config) -> None:
    if config.getoption("--device"):
        environment = dotenv_values(".env")
        if missing := [name for name in ("STREAMLINE_DEVICE", "STREAMLINE_ADMIN_KEY") if not environment.get(name)]:
            raise pytest.UsageError(f"--device needs {' and '.join(missing)} in ./.env, which .env.example describes")


def pytest_xdist_auto_num_workers(config: pytest.Config) -> int | None:
    """One test at a time for the one real device, and one for each processor otherwise."""
    return 1 if config.getoption("--device") else None


@pytest.hookimpl(wrapper=True)
def pytest_runtest_makereport(item: pytest.Item) -> Generator[None, pytest.TestReport, pytest.TestReport]:
    """Show what the last booted device printed in the report of a failure."""
    report = yield
    if report.failed and (devices := item.stash.get(_BOOTED, None)):
        report.sections.append(("Emulated device", devices[-1].state()))
    return report


@pytest.fixture(scope="session")
def real_device(request: pytest.FixtureRequest) -> DeviceApi | None:
    """The device of `.env` with its admin key, or None for an emulated one."""
    if not request.config.getoption("--device"):
        return None
    api = _device_of_env()
    api.wait_until_ready(BOOT_TIMEOUT)
    return api


def _device_of_env() -> DeviceApi:
    # Apart from the fixture, whose variables pytest can print when the device does not answer.
    environment = dotenv_values(".env")
    return DeviceApi(f"http://{environment['STREAMLINE_DEVICE']}", environment["STREAMLINE_ADMIN_KEY"])


@pytest.fixture(scope="session")
def known_bridge(real_device: DeviceApi | None) -> str | None:
    """A bridge that the real device can discover, as host:port."""
    return dotenv_values(".env").get("STREAMLINE_TEST_BRIDGE") if real_device else None


@pytest.fixture(scope="session")
def test_images() -> Path:
    """The images of `nix build .#test-images`."""
    return Path(os.environ["STREAMLINE_TEST_IMAGES"])


@pytest.fixture(scope="session")
def api_methods() -> dict[str, frozenset[str]]:
    """Each path of the device API's contract and its methods."""
    paths: dict[str, dict[str, Any]] = json.loads(Path(os.environ["STREAMLINE_API_CONTRACT"]).read_text())["paths"]
    return {path: frozenset(operations) for path, operations in paths.items()}


@pytest.fixture
def boot_device(
    request: pytest.FixtureRequest, real_device: DeviceApi | None, test_images: Path, tmp_path: Path
) -> Iterator[BootDevice]:
    """Boots a device on new flash, or on the `flash` of an earlier boot.

    With texts to wait for, it returns once the device has printed them and its API answers.
    """
    if real_device is not None:
        pytest.skip("this test erases or restarts the device")
    devices: list[Emulator] = []
    request.node.stash[_BOOTED] = devices

    def start(*until: str, flash: Path | None = None) -> Emulator:
        directory = tmp_path / f"boot-{len(devices)}"
        directory.mkdir()
        if flash is None:
            flash = directory / "flash.bin"
            image = test_images / "qemu/streamline-full.bin"
            shutil.copyfile(image, flash)
            with flash.open("ab") as rest:
                rest.write(b"\xff" * (_FLASH_SIZE - rest.tell()))
        device = boot(flash, directory, ADMIN_KEY)
        devices.append(device)
        if until:
            for text in (*until, CONSOLE_READY):
                device.expect(text)
            device.wait_until_ready()
        return device

    yield start
    for device in devices:
        device.stop()


@pytest.fixture
def provisioned_device(boot_device: BootDevice) -> Emulator:
    """An emulated device that was set up with `ADMIN_KEY` and restarted."""
    device = boot_device(SETUP)
    commission(device)
    return boot_device(PROVISIONED, flash=device.flash)


def commission(device: Emulator) -> None:
    """Set up the Wi-Fi and the admin key, which restarts the device."""
    device.api.post(
        "/api/settings/wifi", {"ssid": "qemu-test-network", "password": WIFI_PASSWORD, "admin_key": ADMIN_KEY}
    )
    device.wait_for_restart()


@pytest.fixture
def device_api(request: pytest.FixtureRequest, real_device: DeviceApi | None) -> DeviceApi:
    """The device under test, without its admin key."""
    api: DeviceApi = real_device or request.getfixturevalue("boot_device")(SETUP).api
    return dataclasses.replace(api, admin_key=None)


@pytest.fixture
def authed_device_api(request: pytest.FixtureRequest, real_device: DeviceApi | None) -> DeviceApi:
    """The device under test, set up, with its admin key."""
    api: DeviceApi = real_device or request.getfixturevalue("provisioned_device").api
    return api
