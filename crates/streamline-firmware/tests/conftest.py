"""The device under test: an emulated one, or the real one of `.env`.

`nix run .#test-firmware` runs the tests with images made for the emulator. The tests of the
API share a new device and a provisioned one in each worker, and every other test has its
own. With `--device`, the tests of the API run on the real device, and those that erase or
restart a device skip.
"""

import contextlib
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
# The emulated device that the running test used last.
_LAST_USED = pytest.StashKey[Emulator | None]()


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


def pytest_runtest_setup(item: pytest.Item) -> None:
    item.config.stash[_LAST_USED] = None


@pytest.hookimpl(wrapper=True)
def pytest_runtest_makereport(item: pytest.Item) -> Generator[None, pytest.TestReport, pytest.TestReport]:
    """Show what the emulated device printed in the report of a failure."""
    report = yield
    if report.failed and (device := item.config.stash[_LAST_USED]):
        report.sections.append(("Emulated device", device.state()))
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
def test_images(real_device: DeviceApi | None) -> Path:
    """The images of `nix build .#test-images`, for a test that needs an emulated device."""
    if real_device is not None:
        pytest.skip("this test erases or restarts the device")
    return Path(os.environ["STREAMLINE_TEST_IMAGES"])


@pytest.fixture(scope="session")
def api_methods() -> dict[str, frozenset[str]]:
    """Each path of the device API's contract and its methods."""
    paths: dict[str, dict[str, Any]] = json.loads(Path(os.environ["STREAMLINE_API_CONTRACT"]).read_text())["paths"]
    return {path: frozenset(operations) for path, operations in paths.items()}


@contextlib.contextmanager
def _emulators(config: pytest.Config, images: Path, directory: Path) -> Iterator[BootDevice]:
    devices: list[Emulator] = []

    def start(*until: str, flash: Path | None = None) -> Emulator:
        boot_directory = directory / f"boot-{len(devices)}"
        boot_directory.mkdir()
        if flash is None:
            flash = boot_directory / "flash.bin"
            shutil.copyfile(images / "qemu/streamline-full.bin", flash)
            with flash.open("ab") as rest:
                rest.write(b"\xff" * (_FLASH_SIZE - rest.tell()))
        device = boot(flash, boot_directory, ADMIN_KEY)
        devices.append(device)
        config.stash[_LAST_USED] = device
        if until:
            for text in (*until, CONSOLE_READY):
                device.expect(text)
            device.wait_until_ready()
        return device

    try:
        yield start
    finally:
        for device in devices:
            device.stop()


@pytest.fixture
def boot_device(pytestconfig: pytest.Config, test_images: Path, tmp_path: Path) -> Iterator[BootDevice]:
    """Boots a device on new flash, or on the `flash` of an earlier boot.

    With texts to wait for, it returns once the device has printed them and its API answers.
    """
    with _emulators(pytestconfig, test_images, tmp_path) as start:
        yield start


@pytest.fixture(scope="session")
def boot_shared_device(
    pytestconfig: pytest.Config, test_images: Path, tmp_path_factory: pytest.TempPathFactory
) -> Iterator[BootDevice]:
    """`boot_device` for devices that every test of a worker uses."""
    with _emulators(pytestconfig, test_images, tmp_path_factory.mktemp("shared")) as start:
        yield start


@pytest.fixture(scope="session")
def shared_new_device(boot_shared_device: BootDevice) -> Emulator:
    """A shared device that waits for its setup."""
    return boot_shared_device(SETUP)


@pytest.fixture(scope="session")
def provisioned_flash(boot_shared_device: BootDevice) -> Path:
    """The flash of a device that was set up with `ADMIN_KEY`, to copy."""
    device = boot_shared_device(SETUP)
    commission(device)
    return device.flash


@pytest.fixture(scope="session")
def shared_provisioned_device(
    boot_shared_device: BootDevice, provisioned_flash: Path, tmp_path_factory: pytest.TempPathFactory
) -> Emulator:
    """A shared device that is set up."""
    flash = shutil.copy(provisioned_flash, tmp_path_factory.mktemp("provisioned"))
    return boot_shared_device(PROVISIONED, flash=Path(flash))


@pytest.fixture
def provisioned_device(boot_device: BootDevice, provisioned_flash: Path, tmp_path: Path) -> Emulator:
    """A device of the test's own that is set up."""
    return boot_device(PROVISIONED, flash=Path(shutil.copy(provisioned_flash, tmp_path)))


def commission(device: Emulator) -> None:
    """Set up the Wi-Fi and the admin key, which restarts the device."""
    device.api.post(
        "/api/settings/wifi", {"ssid": "qemu-test-network", "password": WIFI_PASSWORD, "admin_key": ADMIN_KEY}
    )
    device.wait_for_restart()


@pytest.fixture
def device_api(request: pytest.FixtureRequest, real_device: DeviceApi | None) -> DeviceApi:
    """The device under test, without its admin key."""
    return dataclasses.replace(real_device or _shared(request, "shared_new_device"), admin_key=None)


@pytest.fixture
def authed_device_api(request: pytest.FixtureRequest, real_device: DeviceApi | None) -> DeviceApi:
    """The device under test, set up, with its admin key."""
    return real_device or _shared(request, "shared_provisioned_device")


def _shared(request: pytest.FixtureRequest, fixture: str) -> DeviceApi:
    device: Emulator = request.getfixturevalue(fixture)
    request.config.stash[_LAST_USED] = device
    device.check_running()
    return device.api
