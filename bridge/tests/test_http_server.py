import http.client
import json
import socket
import threading
import time
import unittest
from contextlib import closing
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING
from unittest.mock import patch

from bridge_app import make_test_app

from streamline_bridge import http_server
from streamline_bridge.http import MAX_BODY_BYTES
from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.sources import SourceRegistry

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator


class HttpServerTests(unittest.TestCase):
    """The running server, with limits short enough to wait for and room for one connection."""

    TIMEOUT_SECONDS = 1

    def setUp(self) -> None:
        self.enterContext(patch.object(http_server, "CLIENT_TIMEOUT_SECONDS", self.TIMEOUT_SECONDS))
        self.enterContext(patch.object(http_server, "GRACEFUL_SHUTDOWN_SECONDS", self.TIMEOUT_SECONDS))
        self.registry: SourceRegistry[AudioPipeline] = SourceRegistry(
            lambda: AudioPipeline(4, 0.001, 1, 1.0, start_worker=False), max_sources=2
        )
        app = make_test_app(Path(self.enterContext(TemporaryDirectory())), self.registry)
        self.server = http_server.make_server(app, "127.0.0.1", 0, max_connections=1)
        self.thread = threading.Thread(target=http_server.serve, args=(self.server,), daemon=True)
        self.thread.start()
        self.addCleanup(self.stop)
        self.wait_until(lambda: self.server.started, "the server starts")
        self.port = self.server.servers[0].sockets[0].getsockname()[1]

    def stop(self) -> None:
        self.server.should_exit = True
        self.thread.join(timeout=self.TIMEOUT_SECONDS * 4)
        self.assertFalse(self.thread.is_alive(), "the server stops")

    def wait_until(self, condition: Callable[[], bool], what: str) -> None:
        deadline = time.monotonic() + self.TIMEOUT_SECONDS * 4
        while not condition():
            self.assertLess(time.monotonic(), deadline, what)
            time.sleep(0.01)

    def open_client(self) -> socket.socket:
        client = socket.create_connection(("127.0.0.1", self.port), timeout=10.0)
        self.addCleanup(client.close)
        return client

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
            self.assertTrue(data, response)
            response += data
        return player

    def assert_source_released(self) -> None:
        def released() -> bool:
            source = self.registry.snapshot()["pending"]
            return (source.clients, source.lifecycle.http_clients) == (0, 0)

        self.wait_until(released, "no player holds the source")

    def test_a_player_that_leaves_before_any_audio_releases_its_source(self) -> None:
        self.open_player().close()

        self.assert_source_released()

    def test_the_kernel_probes_a_player_that_gets_no_audio(self) -> None:
        self.open_player()

        (connection,) = self.server.server_state.connections
        assert connection.transport is not None
        accepted = connection.transport.get_extra_info("socket")
        self.assertEqual(accepted.getsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE), 1)
        for wait in (socket.TCP_KEEPIDLE, socket.TCP_KEEPINTVL):
            self.assertLessEqual(accepted.getsockopt(socket.IPPROTO_TCP, wait), http_server.CLIENT_TIMEOUT_SECONDS)

    def test_a_player_that_stops_reading_releases_its_source(self) -> None:
        self.open_player()
        overfills_socket_buffers = bytes(16 * 1024 * 1024)
        with self.registry.lease_recording(None) as source:
            for _ in range(8):  # More than one blocked write and a full queue hold.
                source.hub.clients.publish(overfills_socket_buffers)
                time.sleep(0.01)

        self.assert_source_released()

    def test_a_connection_over_the_limit_is_rejected_until_one_ends(self) -> None:
        player = self.open_player()
        self.assertEqual(self.request("GET", "/health")[0], 503)

        player.close()
        self.assert_source_released()

        self.assertEqual(self.request("GET", "/health")[0], 200)

    def test_a_player_does_not_hold_up_the_shutdown(self) -> None:
        self.open_player()

        self.stop()

    def test_a_body_over_the_limit_is_rejected_the_same_with_and_without_a_length(self) -> None:
        fits = json.dumps({"mode": "tls-psk"}).encode().ljust(MAX_BODY_BYTES)
        for framed in (bytes, lambda body: iter([body])):
            with self.subTest(framed=framed):
                self.assertEqual(self.request("PUT", "/api/transport/mode", framed(fits))[0], 503, "no token is set")
                self.assertEqual(
                    self.request("PUT", "/api/transport/mode", framed(fits + b" ")),
                    (413, "text/plain; charset=utf-8", b"Content Too Large"),
                )


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
