import json
import os
import signal
import socket
import subprocess
import sys
from typing import TYPE_CHECKING

import httpx2
import pytest
from aiohttp.test_utils import get_port_socket
from source_fixtures import packet
from waiting import wait_until

if TYPE_CHECKING:
    from pathlib import Path

HOST = "127.0.0.1"


def ended(bridge: subprocess.Popen[bytes], again: signal.Signals | None) -> bool:
    if again:
        bridge.send_signal(again)
    return bridge.poll() is not None


@pytest.mark.parametrize(
    ("stop", "again", "code"),
    [
        pytest.param(signal.SIGINT, None, 0, id="interrupt"),
        pytest.param(signal.SIGTERM, None, -signal.SIGTERM, id="terminate"),
        pytest.param(signal.SIGTERM, signal.SIGTERM, -signal.SIGTERM, id="terminate until it ends"),
    ],
)
def test_a_stop_signal_saves_the_recording_that_runs(
    stop: signal.Signals, again: signal.Signals | None, code: int, tmp_path: Path
) -> None:
    # These sockets never listen. They keep the ports for the bridge.
    with get_port_socket(HOST, 0, socket.AF_INET) as http, get_port_socket(HOST, 0, socket.AF_INET) as pcm:
        http_port, tcp_port = http.getsockname()[1], pcm.getsockname()[1]
        settings = {
            "STREAMLINE_DATA_DIR": str(tmp_path),
            "STREAMLINE_API_TOKEN": "a" * 16,
            "STREAMLINE_HTTP_BIND": HOST,
            "STREAMLINE_HTTP_PORT": str(http_port),
            "STREAMLINE_TCP_BIND": HOST,
            "STREAMLINE_TCP_PORT": str(tcp_port),
        }
        client = httpx2.Client(
            base_url=f"http://{HOST}:{http_port}",
            headers={"Authorization": f"Bearer {'a' * 16}"},
            # Plain HTTP needs no certificates, which a build does not have.
            transport=httpx2.HTTPTransport(verify=False, retries=8),
        )
        command = [sys.executable, "-m", "streamline_bridge.server"]
        with client, subprocess.Popen(command, env=os.environ | settings) as bridge:
            try:
                client.get("/api/health").raise_for_status()
                with socket.create_connection((HOST, tcp_port)) as device:
                    device.sendall(packet(1))
                    wait_until(lambda: client.get("/api/status").json()["sources"], "the device is a source")
                    client.post("/api/recordings", json={"source": HOST, "title": "Side A"}).raise_for_status()
                    device.sendall(packet(2))
                    wait_until(
                        lambda: client.get("/api/recordings").json()["active"][0]["frames"], "the recording has audio"
                    )
                    bridge.send_signal(stop)
                    wait_until(lambda: ended(bridge, again), "the bridge has ended")
                    assert bridge.returncode == code
            finally:
                bridge.kill()

    [manifest] = (tmp_path / "recordings").glob("*.json")
    assert json.loads(manifest.read_text(encoding="utf-8"))["state"] == "complete"
