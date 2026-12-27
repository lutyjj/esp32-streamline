"""The firmware in Espressif's QEMU.

A restart is out of contract there: the emulated network card survives a reset that
real hardware clears, and crashes the next boot. So QEMU exits when the device
restarts, and the next boot is another QEMU on the same flash file.
"""

import asyncio
import re
import socket
import struct
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

from device_api import DeviceApi
from qemu.qmp import QMPClient

BOOT_TIMEOUT = 120.0
RESTART_TIMEOUT = 60.0
_MONITOR_TIMEOUT = 30.0
_POLL_INTERVAL = 0.05

# Empty but for the two words that hold the revision of the chip, which is 3. The
# bootloader refuses an older one.
_EFUSES = struct.pack("<12xI4xI100x", 1 << 15, 1 << 20)

# What the firmware prints when it panics.
_PANICS = (
    b"Guru Meditation Error",
    b"abort() was called",
    b"assert failed:",
    b"A stack overflow in task",
    b"panicked at",
)
# ESP-IDF prints a line from an interrupt with no timestamp, and in the middle of any line
# that a task prints then.
_INTERRUPT_LINE = re.compile(rb"[EWIDV] [\w.-]+: [^\r\n]*\r?\n")
# A forwarding rule in QEMU's `info usernet`.
_HOST_FORWARD = re.compile(r"(TCP|UDP).HOST_FORWARD.*?127\.0\.0\.1\s+(\d+)\s+10\.")
_LAST_LINES = 80


@dataclass
class Emulator:
    """One boot of an emulated device."""

    flash: Path
    api: DeviceApi
    dns_port: int
    process: subprocess.Popen[bytes]
    serial: Path
    _position: int = field(default=0, init=False)

    def output(self) -> bytes:
        """What the device printed so far, without the lines from interrupts."""
        return _INTERRUPT_LINE.sub(b"", self.serial.read_bytes())

    def expect(self, text: str, timeout: float = BOOT_TIMEOUT) -> bytes:
        """Wait until the device prints `text`, and return what it printed before."""
        deadline = time.monotonic() + timeout
        while True:
            exited = self.process.poll() is not None
            output = self.output()
            found = output.find(text.encode(), self._position)
            if found >= 0:
                before = output[self._position : found]
                self._position = found + len(text)
                return before
            if exited or time.monotonic() >= deadline:
                raise AssertionError(f"the device did not print {text!r}")
            time.sleep(_POLL_INTERVAL)

    def wait_until_ready(self) -> None:
        """Wait until the API answers."""
        self.api.wait_until_ready(BOOT_TIMEOUT, self.check_running)

    def wait_for_restart(self, timeout: float = RESTART_TIMEOUT) -> None:
        """Wait until the device restarts by itself, which ends this boot."""
        try:
            self.process.wait(timeout)
        except subprocess.TimeoutExpired:
            raise AssertionError("the device did not restart") from None
        output = self.output()
        assert not any(panic in output for panic in _PANICS), "the device panicked"

    def stop(self) -> None:
        self.process.kill()
        self.process.wait()

    def state(self) -> str:
        """Whether the device runs, where its files are, and what it printed last."""
        status = self.process.poll()
        state = "QEMU runs" if status is None else f"QEMU exited with status {status}"
        last = b"\n".join(self.output().splitlines()[-_LAST_LINES:]).decode(errors="replace")
        return f"{state}. Its serial log is {self.serial} and its flash is {self.flash}. The last output:\n{last}"

    def check_running(self) -> None:
        assert self.process.poll() is None, "the device stopped"


def boot(flash: Path, directory: Path, admin_key: str) -> Emulator:
    """Start a device on `flash`, with its other files in `directory`."""
    efuses = directory / "efuses.bin"
    efuses.write_bytes(_EFUSES)
    serial = directory / "serial.log"
    serial.touch()
    monitor, qemu_monitor = socket.socketpair()
    with monitor, qemu_monitor:
        process = subprocess.Popen(
            [
                "qemu-system-xtensa",
                *("-machine", "esp32"),
                *("-display", "none"),
                *("-serial", f"file:{serial}"),
                *("-chardev", f"socket,id=monitor,fd={qemu_monitor.fileno()}"),
                *("-mon", "chardev=monitor,mode=control"),
                *("-drive", f"file={flash},if=mtd,format=raw"),
                *("-drive", f"file={efuses},if=none,format=raw,id=efuses"),
                *("-global", "driver=nvram.esp32.efuse,property=drive,value=efuses"),
                # They measure the load of this computer, not the program. ESP-IDF turns them off too.
                *("-global", "driver=timer.esp32.timg,property=wdt_disable,value=true"),
                *("-nic", "user,model=open_eth,hostfwd=tcp:127.0.0.1:0-:80,hostfwd=udp:127.0.0.1:0-:53"),
                "-no-reboot",
            ],
            stdin=subprocess.DEVNULL,
            pass_fds=[qemu_monitor.fileno()],
        )
        try:
            ports = asyncio.run(_forwarded_ports(monitor))
        except BaseException:
            process.kill()
            raise
    return Emulator(flash, DeviceApi(f"http://127.0.0.1:{ports['TCP']}", admin_key), ports["UDP"], process, serial)


async def _forwarded_ports(monitor: socket.socket) -> dict[str, int]:
    """The ports that QEMU chose for the device's HTTP server, on TCP, and its DNS server, on UDP."""
    qmp = QMPClient()
    async with asyncio.timeout(_MONITOR_TIMEOUT):
        await qmp.connect(monitor)
        try:
            report = await qmp.execute("human-monitor-command", {"command-line": "info usernet"})
        finally:
            await qmp.disconnect()
    ports = {protocol: int(port) for protocol, port in _HOST_FORWARD.findall(str(report))}
    assert ports.keys() == {"TCP", "UDP"}, f"QEMU does not forward both ports: {report!r}"
    return ports
