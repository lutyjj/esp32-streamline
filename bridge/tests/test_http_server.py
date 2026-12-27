import http.client
import json
import socket
import threading
import time
from contextlib import ExitStack, closing
from typing import TYPE_CHECKING

import pytest
from bridge_app import make_test_app
from waiting import wait_until

from streamline_bridge.http import server
from streamline_bridge.http.errors import MAX_BODY_BYTES

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator
    from pathlib import Path

    from streamline_bridge.sources import SourceRegistry


# Short enough to wait for.
TIMEOUT_SECONDS = 1


class RunningServer:
    """The server with room for one connection, and the clients that a test opens."""

    def __init__(self, data: Path, sources: SourceRegistry, clients: ExitStack) -> None:
        self.sources = sources
        self.server = server.make_server(make_test_app(data, sources), "127.0.0.1", 0, max_connections=1)
        self.thread = threading.Thread(target=server.serve, args=(self.server,), daemon=True)
        self.thread.start()
        self._clients = clients
        clients.callback(self.stop)
        wait_until(lambda: self.server.started, "the server starts")
        self.port = self.server.servers[0].sockets[0].getsockname()[1]

    def stop(self) -> None:
        self.server.should_exit = True
        self.thread.join(timeout=TIMEOUT_SECONDS * 4)
        assert not self.thread.is_alive(), "the server stops"

    def open_client(self) -> socket.socket:
        return self._clients.enter_context(socket.create_connection(("127.0.0.1", self.port), timeout=10.0))

    def request(
        self, method: str, path: str, body: bytes | Iterator[bytes] | None = None
    ) -> tuple[int, str | None, bytes]:
        """Send a request on its own connection, bytes with their length and an iterator in chunks."""
        with closing(http.client.HTTPConnection("127.0.0.1", self.port, timeout=10.0)) as connection:
            connection.request(method, path, body)
            answer = connection.getresponse()
            return answer.status, answer.getheader("Content-Type"), answer.read()

    def open_player(self) -> socket.socket:
        """Open the WAV stream before any device has connected."""
        player = self.open_client()
        player.sendall(b"GET /streamline.wav HTTP/1.1\r\nHost: bridge\r\n\r\n")
        response = b""
        while b"RIFF" not in response:
            data = player.recv(4096)
            assert data, response
            response += data
        return player

    def assert_source_released(self) -> None:
        def released() -> bool:
            source = self.sources.snapshot()["pending"]
            return (source.clients, source.lifecycle.http_clients) == (0, 0)

        wait_until(released, "no player holds the source")


@pytest.fixture
def bridge(tmp_path: Path, sources: SourceRegistry, monkeypatch: pytest.MonkeyPatch) -> Iterator[RunningServer]:
    monkeypatch.setattr(server, "CLIENT_TIMEOUT_SECONDS", TIMEOUT_SECONDS)
    monkeypatch.setattr(server, "GRACEFUL_SHUTDOWN_SECONDS", TIMEOUT_SECONDS)
    with ExitStack() as clients:
        yield RunningServer(tmp_path, sources, clients)


def test_a_player_that_leaves_before_any_audio_releases_its_source(bridge: RunningServer) -> None:
    bridge.open_player().close()

    bridge.assert_source_released()


def test_the_kernel_probes_a_player_that_gets_no_audio(bridge: RunningServer) -> None:
    bridge.open_player()

    (connection,) = bridge.server.server_state.connections
    assert connection.transport is not None
    accepted = connection.transport.get_extra_info("socket")
    assert accepted.getsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE) == 1
    for wait in (socket.TCP_KEEPIDLE, socket.TCP_KEEPINTVL):
        assert accepted.getsockopt(socket.IPPROTO_TCP, wait) <= server.CLIENT_TIMEOUT_SECONDS


def test_a_player_that_stops_reading_releases_its_source(bridge: RunningServer) -> None:
    bridge.open_player()
    overfills_socket_buffers = bytes(16 * 1024 * 1024)
    with bridge.sources.lease(None, "recording") as source:
        for _ in range(8):  # More than one blocked write and a full queue hold.
            source.pipeline.clients.publish(overfills_socket_buffers)
            time.sleep(0.01)

    bridge.assert_source_released()


def test_a_connection_over_the_limit_is_rejected_until_one_ends(bridge: RunningServer) -> None:
    player = bridge.open_player()
    assert bridge.request("GET", "/api/health")[0] == 503

    player.close()
    bridge.assert_source_released()

    assert bridge.request("GET", "/api/health")[0] == 200


def test_a_player_does_not_hold_up_the_shutdown(bridge: RunningServer) -> None:
    bridge.open_player()

    bridge.stop()


@pytest.mark.parametrize("framed", [bytes, lambda body: iter([body])], ids=["length", "chunks"])
def test_a_body_over_the_limit_is_rejected(
    bridge: RunningServer, framed: Callable[[bytes], bytes | Iterator[bytes]]
) -> None:
    fits = json.dumps({"mode": "tls-psk"}).encode().ljust(MAX_BODY_BYTES)

    assert bridge.request("PUT", "/api/transport/mode", framed(fits))[0] == 503, "no token is set"
    assert bridge.request("PUT", "/api/transport/mode", framed(fits + b" ")) == (
        413,
        "text/plain; charset=utf-8",
        b"Content Too Large",
    )
