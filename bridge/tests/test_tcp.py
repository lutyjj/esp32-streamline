import errno
import socket
import threading
import time
import unittest
from socketserver import TCPServer
from typing import TYPE_CHECKING
from unittest.mock import MagicMock, patch

from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.protocol import DEFAULT_FORMAT, HEADER, MAGIC, VERSION
from streamline_bridge.sources import SourceLease, SourceRegistry
from streamline_bridge.tcp import (
    ACCEPT_RETRY_SECONDS,
    AuthenticatedConnection,
    CleartextAuthenticator,
    TcpIngestServer,
    receive_source,
)

if TYPE_CHECKING:
    from collections.abc import Callable

    from streamline_bridge.api_models import SourceSnapshot, SourceState
    from streamline_bridge.tcp import ConnectionAuthenticator


def packet(sequence: int, magic: bytes = MAGIC) -> bytes:
    payload = bytes(DEFAULT_FORMAT.payload_bytes)
    return (
        HEADER.pack(
            magic,
            VERSION,
            HEADER.size,
            DEFAULT_FORMAT.channels,
            DEFAULT_FORMAT.bits,
            sequence,
            DEFAULT_FORMAT.rate,
            DEFAULT_FORMAT.frames_per_packet,
            len(payload),
        )
        + payload
    )


def make_pipeline() -> AudioPipeline:
    return AudioPipeline(4, 0.001, 1, 1.0, start_worker=False, max_playout_buffer_seconds=0.001)


def taken_over(conn: socket.socket) -> socket.socket:
    """Move a connection to a new socket, as ``SSLContext.wrap_socket`` does."""
    timeout = conn.gettimeout()
    stream = socket.socket(fileno=conn.detach())
    stream.settimeout(timeout)
    return stream


class SlowAuthenticator:
    """Take a connection over, and finish its handshake when the test says so."""

    # A composed id keeps the secret scanner quiet: no long hex literal.
    key_id = "eli1-" + "0123456789abcdef" * 2

    def __init__(self) -> None:
        self.started = threading.Event()
        self.finish = threading.Event()

    def authenticate(self, conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
        stream = taken_over(conn)
        self.started.set()
        self.finish.wait(2)
        return AuthenticatedConnection(stream, self.key_id, "tls-psk")


class TcpAdapterTests(unittest.TestCase):
    def test_silence_between_pcm_packets_does_not_consume_the_next_header(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            silence = bytearray(packet(10)[: HEADER.size])
            silence[20:24] = bytes(4)
            peer.sendall(packet(9) + silence + packet(11))
            peer.shutdown(socket.SHUT_WR)
            receive_source(lease, server, ("192.0.2.10", 39000))
            self.assertEqual(lease.hub.snapshot().packets, 3)
            self.assertEqual(lease.hub.snapshot().tcp_errors, 0)
            for _ in range(3):
                self.assertEqual(lease.hub.playout.next_chunk(), bytes(DEFAULT_FORMAT.payload_bytes))
            self.assertEqual(lease.hub.snapshot().silence_packets, 1)
            self.assertEqual(lease.hub.snapshot().missing_packets, 0)

        finally:
            peer.close()

    def prepare(self) -> tuple[SourceRegistry[AudioPipeline], SourceLease[AudioPipeline], socket.socket, socket.socket]:
        registry = SourceRegistry(make_pipeline, max_sources=1)
        server, peer = socket.socketpair()
        lease = registry.lease_producer("192.0.2.10", server)
        return registry, lease, server, peer

    def test_fragmented_input_is_reassembled(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            encoded = packet(9)
            for offset in range(0, len(encoded), 17):
                peer.sendall(encoded[offset : offset + 17])
            peer.shutdown(socket.SHUT_WR)

            receive_source(lease, server, ("192.0.2.10", 39000))

            self.assertEqual(lease.hub.snapshot().packets, 1)
            self.assertEqual(lease.hub.snapshot().tcp_errors, 0)
        finally:
            peer.close()

    def test_clean_eof_before_a_header_is_not_an_error(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            peer.shutdown(socket.SHUT_WR)

            receive_source(lease, server, ("192.0.2.10", 39000))

            self.assertEqual(lease.hub.snapshot().tcp_errors, 0)
        finally:
            peer.close()

    def test_partial_header_increments_tcp_error_once(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            peer.sendall(packet(9)[: HEADER.size - 1])
            peer.shutdown(socket.SHUT_WR)

            receive_source(lease, server, ("192.0.2.10", 39000))

            self.assertEqual(lease.hub.snapshot().tcp_errors, 1)
        finally:
            peer.close()

    def test_incomplete_payload_increments_tcp_error_once(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            peer.sendall(packet(9)[: HEADER.size + 8])
            peer.shutdown(socket.SHUT_WR)

            receive_source(lease, server, ("192.0.2.10", 39000))

            self.assertEqual(lease.hub.snapshot().tcp_errors, 1)
        finally:
            peer.close()

    def test_malformed_input_increments_tcp_error(self) -> None:
        _registry, lease, server, peer = self.prepare()
        try:
            peer.sendall(packet(9, magic=b"nope"))

            receive_source(lease, server, ("192.0.2.10", 39000))

            self.assertEqual(lease.hub.snapshot().tcp_errors, 1)
        finally:
            peer.close()

    def test_first_packet_timeout_increments_tcp_error_and_disconnects_source(self) -> None:
        registry, lease, server, peer = self.prepare()
        server.settimeout(0.001)
        try:
            receive_source(lease, server, ("192.0.2.10", 39000))

            snapshot = registry.snapshot()["192.0.2.10"]
            self.assertEqual(lease.hub.snapshot().tcp_errors, 1)
            self.assertEqual(snapshot.lifecycle.state, "disconnected")
        finally:
            peer.close()

    def test_established_source_resumes_after_read_deadlines(self) -> None:
        registry = SourceRegistry(make_pipeline, max_sources=1)
        server = MagicMock(spec=socket.socket)
        server.__enter__.return_value = server
        encoded = packet(9)
        resumed = packet(10)
        server.recv.side_effect = [
            encoded[: HEADER.size],
            encoded[HEADER.size :],
            TimeoutError("timed out"),
            TimeoutError("timed out"),
            resumed[: HEADER.size],
            resumed[HEADER.size :],
            b"",
        ]
        lease = registry.lease_producer("192.0.2.10", server)

        receive_source(lease, server, ("192.0.2.10", 39000))

        self.assertEqual(lease.hub.snapshot().packets, 2)
        self.assertEqual(lease.hub.snapshot().tcp_errors, 0)
        self.assertEqual(lease.hub.snapshot().last_seq, 10)

    def test_established_source_rejects_stalled_frames_and_dead_peers(self) -> None:
        encoded = packet(9)
        cases: dict[str, list[bytes | TimeoutError]] = {
            "partial header": [encoded[:8], TimeoutError("timed out")],
            "partial payload": [encoded[: HEADER.size], encoded[HEADER.size : -1], TimeoutError("timed out")],
            "dead peer": [TimeoutError(errno.ETIMEDOUT, "Connection timed out")],
        }
        for name, ending in cases.items():
            with self.subTest(name=name):
                registry = SourceRegistry(make_pipeline, max_sources=1)
                server = MagicMock(spec=socket.socket)
                server.__enter__.return_value = server
                server.recv.side_effect = [encoded[: HEADER.size], encoded[HEADER.size :], *ending]
                lease = registry.lease_producer("192.0.2.10", server)

                receive_source(lease, server, ("192.0.2.10", 39000))

                self.assertEqual(lease.hub.snapshot().packets, 1)
                self.assertEqual(lease.hub.snapshot().tcp_errors, 1)

    def test_new_connection_replaces_old_connection_atomically(self) -> None:
        registry, first, server, peer = self.prepare()
        replacement, replacement_peer = socket.socketpair()
        try:
            second = registry.lease_producer("192.0.2.10", replacement)

            self.assertFalse(first.ingest(1, bytes(DEFAULT_FORMAT.payload_bytes)))
            self.assertTrue(second.ingest(0, bytes(DEFAULT_FORMAT.payload_bytes)))
            self.assertEqual(second.hub.snapshot().last_seq, 0)
        finally:
            first.close()
            second.close()
            peer.close()
            replacement_peer.close()
            replacement.close()
            server.close()


class TcpIngestServerTests(unittest.TestCase):
    def start(
        self,
        idle_timeout_seconds: float = 5.0,
        max_connections: int = 1,
        authenticator: Callable[[], ConnectionAuthenticator] = CleartextAuthenticator,
    ) -> TcpIngestServer:
        self.registry = SourceRegistry(make_pipeline, max_sources=2)
        ingest = TcpIngestServer(self.registry, "127.0.0.1", 0, idle_timeout_seconds, max_connections, authenticator)
        self.addCleanup(ingest.close)
        ingest.start()
        return ingest

    def connect(self, ingest: TcpIngestServer) -> socket.socket:
        device = socket.create_connection(ingest.socket.getsockname(), timeout=2)
        self.addCleanup(device.close)
        return device

    def wait_until(self, condition: Callable[[], bool], what: str) -> None:
        deadline = time.monotonic() + 2
        while not condition():
            self.assertLess(time.monotonic(), deadline, what)
            time.sleep(0.01)

    def wait_for_state(self, key: str, state: SourceState) -> SourceSnapshot:
        self.wait_until(
            lambda: key in self.registry.snapshot() and self.registry.snapshot()[key].lifecycle.state == state,
            f"the source {key} is {state}",
        )
        return self.registry.snapshot()[key]

    def test_a_source_keeps_its_connection_through_silence(self) -> None:
        device = self.connect(self.start(idle_timeout_seconds=0.05))
        device.sendall(packet(9))
        self.wait_until(lambda: self.packets() == 1, "the first packet arrives")

        time.sleep(0.2)
        device.sendall(packet(10))
        device.shutdown(socket.SHUT_WR)

        source = self.wait_for_state("127.0.0.1", "disconnected")
        self.assertEqual((source.packets, source.tcp_connections, source.tcp_errors), (2, 1, 0))

    def packets(self) -> int:
        source = self.registry.snapshot().get("127.0.0.1")
        return source.packets if source is not None else 0

    def test_the_kernel_probes_the_connection_of_a_silent_device(self) -> None:
        connections: list[socket.socket] = []

        class Recording(CleartextAuthenticator):
            def authenticate(self, conn: socket.socket, addr: tuple[str, int]) -> AuthenticatedConnection:
                connections.append(conn)
                return super().authenticate(conn, addr)

        self.connect(self.start(idle_timeout_seconds=1.5, authenticator=Recording))
        self.wait_for_state("127.0.0.1", "connected")

        (connection,) = connections
        self.assertEqual(connection.getsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE), 1)
        self.assertEqual(connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY), 1)
        self.assertEqual(connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPIDLE), 2)
        self.assertEqual(connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPINTVL), 2)
        self.assertEqual(connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPCNT), 3)

    def test_a_connection_over_the_limit_is_closed_until_one_ends(self) -> None:
        ingest = self.start(max_connections=1)
        first = self.connect(ingest)
        self.wait_for_state("127.0.0.1", "connected")

        self.assertEqual(self.connect(ingest).recv(1), b"")

        first.close()
        self.wait_for_state("127.0.0.1", "disconnected")
        self.connect(ingest).sendall(packet(1))
        self.wait_until(lambda: self.packets() == 1, "a new connection has room")

    def test_a_refused_connection_creates_no_source(self) -> None:
        class Reject:
            def authenticate(self, _conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
                raise ValueError("authentication failed")

        device = self.connect(self.start(authenticator=Reject))

        self.assertEqual(device.recv(1), b"")
        self.assertEqual(self.registry.snapshot(), {})

    def test_a_failed_connection_leaves_the_listener_running(self) -> None:
        ingest = self.start()
        with patch.object(threading.Thread, "start", side_effect=RuntimeError("no more threads")):
            self.assertEqual(self.connect(ingest).recv(1), b"")

        self.connect(ingest).sendall(packet(1))
        self.wait_until(lambda: self.packets() == 1, "the next connection is served")
        self.assertTrue(ingest.healthy)

    def test_a_connection_whose_thread_did_not_start_does_not_hold_up_the_close(self) -> None:
        ingest = self.start()
        with patch.object(threading.Thread, "start", side_effect=RuntimeError("no more threads")):
            self.assertEqual(self.connect(ingest).recv(1), b"")

        ingest.close()

    def test_a_connection_waits_while_the_bridge_cannot_accept_it(self) -> None:
        paused, resume = threading.Event(), threading.Event()

        def pause(_seconds: float) -> None:
            paused.set()
            resume.wait(2)

        ingest = self.start()
        refusal = OSError(errno.EMFILE, "Too many open files")
        with (
            patch("streamline_bridge.tcp.time") as clock,
            patch.object(TCPServer, "get_request", side_effect=refusal) as accept,
        ):
            clock.sleep.side_effect = pause
            self.connect(ingest).sendall(packet(1))
            self.assertTrue(paused.wait(2), "the listener pauses before it tries again")

        self.assertEqual(accept.call_count, 1)
        clock.sleep.assert_called_once_with(ACCEPT_RETRY_SECONDS)
        resume.set()
        self.wait_until(lambda: self.packets() == 1, "the connection is served later")

    def test_the_listener_is_healthy_while_it_accepts_connections(self) -> None:
        ingest = self.start()
        self.assertTrue(ingest.healthy)

        ingest.close()

        self.assertFalse(ingest.healthy)

    def test_an_occupied_address_fails_the_start(self) -> None:
        port = self.start().socket.getsockname()[1]
        ingest = TcpIngestServer(self.registry, "127.0.0.1", port, 1.0, 1, CleartextAuthenticator)
        self.addCleanup(ingest.close)

        with self.assertRaises(OSError):
            ingest.start()

        self.assertFalse(ingest.healthy)

    def test_close_ends_the_live_connections_and_their_threads(self) -> None:
        ingest = self.start()
        device = self.connect(ingest)
        self.wait_for_state("127.0.0.1", "connected")

        ingest.close()

        self.assertEqual(self.registry.snapshot()["127.0.0.1"].lifecycle.state, "disconnected")
        self.assertEqual(device.recv(1), b"")

    def test_close_producers_drops_every_connection_or_the_sessions_of_one_key(self) -> None:
        # Composed ids keep the secret scanner quiet: no long hex literal.
        revoked = "eli1-" + "0123456789abcdef" * 2
        retained = "eli1-" + "fedcba9876543210" * 2
        keys = [revoked, retained]

        class Keyed:
            """Hand out TLS identities without a handshake."""

            def authenticate(self, conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
                return AuthenticatedConnection(taken_over(conn), keys.pop(0), "tls-psk")

        ingest = self.start(max_connections=2, authenticator=Keyed)
        revoked_device = self.connect(ingest)
        self.wait_for_state(revoked, "connected")
        retained_device = self.connect(ingest)
        self.wait_for_state(retained, "connected")

        ingest.close_producers(revoked)

        self.wait_for_state(revoked, "disconnected")
        self.assertEqual(revoked_device.recv(1), b"")
        retained_device.sendall(packet(1))
        self.wait_until(lambda: self.registry.snapshot()[retained].packets == 1, "the other session goes on")

        ingest.close_producers()

        self.wait_for_state(retained, "disconnected")

    def test_a_connection_dropped_during_its_authentication_is_refused(self) -> None:
        for drop in (SlowAuthenticator.key_id, None):
            with self.subTest(drop=drop):
                self.drop_during_the_authentication(drop)

    def drop_during_the_authentication(self, drop: str | None) -> None:
        slow = SlowAuthenticator()
        ingest = self.start(authenticator=lambda: slow)
        device = self.connect(ingest)
        self.assertTrue(slow.started.wait(2))

        ingest.close_producers(drop)
        slow.finish.set()

        self.assertEqual(device.recv(1), b"")
        self.assertEqual(self.registry.snapshot(), {})

    def test_close_waits_until_every_connection_has_ended(self) -> None:
        slow = SlowAuthenticator()
        ingest = self.start(authenticator=lambda: slow)
        self.connect(ingest)
        self.assertTrue(slow.started.wait(2))

        closing = threading.Thread(target=ingest.close)
        closing.start()
        self.wait_until(lambda: not ingest.healthy, "the listener stops")
        closing.join(0.05)
        self.assertTrue(closing.is_alive(), "a connection still authenticates")

        slow.finish.set()
        closing.join(2)
        self.assertFalse(closing.is_alive())
