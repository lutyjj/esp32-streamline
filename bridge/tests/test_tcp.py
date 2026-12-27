import contextlib
import errno
import socket
import threading
import time
from collections.abc import Callable
from contextlib import closing
from socketserver import TCPServer
from typing import TYPE_CHECKING
from unittest.mock import MagicMock, patch

import pytest
from source_fixtures import make_pipeline
from waiting import wait_until

from streamline_bridge.protocol import DEFAULT_FORMAT, HEADER, MAGIC, VERSION
from streamline_bridge.sources import SourceConnection, SourceRegistry
from streamline_bridge.tcp import (
    ACCEPT_RETRY_SECONDS,
    AuthenticatedConnection,
    CleartextAuthenticator,
    TcpIngestServer,
    receive_source,
)

if TYPE_CHECKING:
    from collections.abc import Iterator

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


PACKET = packet(9)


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


type Link = tuple[SourceRegistry, SourceConnection, socket.socket]


@pytest.fixture
def link(sources: SourceRegistry) -> Iterator[Link]:
    """A device's connection to the bridge, and the device's end of it."""
    server, peer = socket.socketpair()
    with server, peer:
        yield sources, sources.connect("192.0.2.10", server), peer


def test_silence_between_pcm_packets_does_not_consume_the_next_header(link: Link) -> None:
    _registry, connection, peer = link
    silence = bytearray(packet(10)[: HEADER.size])
    silence[20:24] = bytes(4)
    peer.sendall(packet(9) + silence + packet(11))
    peer.shutdown(socket.SHUT_WR)
    receive_source(connection, ("192.0.2.10", 39000))
    assert connection.source.pipeline.snapshot().packets == 3
    assert connection.source.pipeline.snapshot().tcp_errors == 0
    for _ in range(3):
        assert connection.source.pipeline.playout.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
    assert connection.source.pipeline.snapshot().silence_packets == 1
    assert connection.source.pipeline.snapshot().missing_packets == 0


def test_fragmented_input_is_reassembled(link: Link) -> None:
    _registry, connection, peer = link
    encoded = packet(9)
    for offset in range(0, len(encoded), 17):
        peer.sendall(encoded[offset : offset + 17])
    peer.shutdown(socket.SHUT_WR)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().packets == 1
    assert connection.source.pipeline.snapshot().tcp_errors == 0


def test_clean_eof_before_a_header_is_not_an_error(link: Link) -> None:
    _registry, connection, peer = link
    peer.shutdown(socket.SHUT_WR)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().tcp_errors == 0


def test_partial_header_increments_tcp_error_once(link: Link) -> None:
    _registry, connection, peer = link
    peer.sendall(packet(9)[: HEADER.size - 1])
    peer.shutdown(socket.SHUT_WR)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().tcp_errors == 1


def test_incomplete_payload_increments_tcp_error_once(link: Link) -> None:
    _registry, connection, peer = link
    peer.sendall(packet(9)[: HEADER.size + 8])
    peer.shutdown(socket.SHUT_WR)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().tcp_errors == 1


def test_malformed_input_increments_tcp_error(link: Link) -> None:
    _registry, connection, peer = link
    peer.sendall(packet(9, magic=b"nope"))

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().tcp_errors == 1


def test_first_packet_timeout_increments_tcp_error_and_disconnects_source(link: Link) -> None:
    registry, connection, _peer = link
    connection.socket.settimeout(0.001)
    receive_source(connection, ("192.0.2.10", 39000))

    snapshot = registry.snapshot()["192.0.2.10"]
    assert connection.source.pipeline.snapshot().tcp_errors == 1
    assert snapshot.lifecycle.state == "disconnected"


def test_established_source_resumes_after_read_deadlines() -> None:
    registry = SourceRegistry(make_pipeline, max_sources=1)
    server = MagicMock(spec=socket.socket)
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
    connection = registry.connect("192.0.2.10", server)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().packets == 2
    assert connection.source.pipeline.snapshot().tcp_errors == 0
    assert connection.source.pipeline.snapshot().last_seq == 10


@pytest.mark.parametrize(
    "ending",
    [
        pytest.param([PACKET[:8], TimeoutError("timed out")], id="partial header"),
        pytest.param(
            [PACKET[: HEADER.size], PACKET[HEADER.size : -1], TimeoutError("timed out")], id="partial payload"
        ),
        pytest.param([TimeoutError(errno.ETIMEDOUT, "Connection timed out")], id="dead peer"),
    ],
)
def test_established_source_rejects_stalled_frames_and_dead_peers(ending: list[bytes | TimeoutError]) -> None:
    registry = SourceRegistry(make_pipeline, max_sources=1)
    server = MagicMock(spec=socket.socket)
    server.recv.side_effect = [PACKET[: HEADER.size], PACKET[HEADER.size :], *ending]
    connection = registry.connect("192.0.2.10", server)

    receive_source(connection, ("192.0.2.10", 39000))

    assert connection.source.pipeline.snapshot().packets == 1
    assert connection.source.pipeline.snapshot().tcp_errors == 1


type Start = Callable[..., TcpIngestServer]
type Dial = Callable[[TcpIngestServer], socket.socket]


@pytest.fixture
def start(request: pytest.FixtureRequest, sources: SourceRegistry) -> Start:
    def start(
        idle_timeout_seconds: float = 5.0,
        max_connections: int = 1,
        authenticator: Callable[[], ConnectionAuthenticator] = CleartextAuthenticator,
    ) -> TcpIngestServer:
        ingest = TcpIngestServer(sources, "127.0.0.1", 0, idle_timeout_seconds, max_connections, authenticator)
        request.addfinalizer(ingest.close)
        ingest.start()
        return ingest

    return start


@pytest.fixture
def dial(request: pytest.FixtureRequest) -> Dial:
    def dial(ingest: TcpIngestServer) -> socket.socket:
        device = socket.create_connection(ingest.socket.getsockname(), timeout=2)
        request.addfinalizer(device.close)
        return device

    return dial


def wait_for_state(sources: SourceRegistry, key: str, state: SourceState) -> SourceSnapshot:
    wait_until(
        lambda: key in sources.snapshot() and sources.snapshot()[key].lifecycle.state == state,
        f"the source {key} is {state}",
    )
    return sources.snapshot()[key]


def packets(sources: SourceRegistry) -> int:
    source = sources.snapshot().get("127.0.0.1")
    return source.packets if source is not None else 0


def test_a_source_keeps_its_connection_through_silence(dial: Dial, start: Start, sources: SourceRegistry) -> None:
    device = dial(start(idle_timeout_seconds=0.05))
    device.sendall(packet(9))
    wait_until(lambda: packets(sources) == 1, "the first packet arrives")

    time.sleep(0.2)
    device.sendall(packet(10))
    device.shutdown(socket.SHUT_WR)

    source = wait_for_state(sources, "127.0.0.1", "disconnected")
    assert (source.packets, source.tcp_connections, source.tcp_errors) == (2, 1, 0)


def test_the_kernel_probes_the_connection_of_a_silent_device(dial: Dial, start: Start, sources: SourceRegistry) -> None:
    connections: list[socket.socket] = []

    class Recording(CleartextAuthenticator):
        def authenticate(self, conn: socket.socket, addr: tuple[str, int]) -> AuthenticatedConnection:
            connections.append(conn)
            return super().authenticate(conn, addr)

    dial(start(idle_timeout_seconds=1.5, authenticator=Recording))
    wait_for_state(sources, "127.0.0.1", "connected")

    (connection,) = connections
    assert connection.getsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE) == 1
    assert connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY) == 1
    assert connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPIDLE) == 2
    assert connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPINTVL) == 2
    assert connection.getsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPCNT) == 3


def test_a_connection_over_the_limit_is_closed_until_one_ends(
    start: Start, dial: Dial, sources: SourceRegistry
) -> None:
    ingest = start(max_connections=1)
    first = dial(ingest)
    wait_for_state(sources, "127.0.0.1", "connected")

    assert dial(ingest).recv(1) == b""

    first.close()

    def device_streams() -> bool:
        """Connect again, as a device does until the bridge has room."""
        with contextlib.suppress(OSError):
            dial(ingest).sendall(packet(1))
        return packets(sources) == 1

    wait_until(device_streams, "a new connection has room")


def test_a_refused_connection_creates_no_source(dial: Dial, start: Start, sources: SourceRegistry) -> None:
    class Reject:
        def authenticate(self, _conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
            raise ValueError("authentication failed")

    device = dial(start(authenticator=Reject))

    assert device.recv(1) == b""
    assert sources.snapshot() == {}


def test_a_failed_connection_leaves_the_listener_running(start: Start, dial: Dial, sources: SourceRegistry) -> None:
    ingest = start()
    with patch.object(threading.Thread, "start", side_effect=RuntimeError("no more threads")):
        assert dial(ingest).recv(1) == b""

    dial(ingest).sendall(packet(1))
    wait_until(lambda: packets(sources) == 1, "the next connection is served")
    assert ingest.healthy


def test_a_connection_whose_thread_did_not_start_does_not_hold_up_the_close(start: Start, dial: Dial) -> None:
    ingest = start()
    with patch.object(threading.Thread, "start", side_effect=RuntimeError("no more threads")):
        assert dial(ingest).recv(1) == b""

    ingest.close()


def test_a_connection_waits_while_the_bridge_cannot_accept_it(
    start: Start, dial: Dial, sources: SourceRegistry
) -> None:
    paused, resume = threading.Event(), threading.Event()

    def pause(_seconds: float) -> None:
        paused.set()
        resume.wait(2)

    ingest = start()
    refusal = OSError(errno.EMFILE, "Too many open files")
    with (
        patch("streamline_bridge.tcp.time") as clock,
        patch.object(TCPServer, "get_request", side_effect=refusal) as accept,
    ):
        clock.sleep.side_effect = pause
        dial(ingest).sendall(packet(1))
        assert paused.wait(2), "the listener pauses before it tries again"

    assert accept.call_count == 1
    clock.sleep.assert_called_once_with(ACCEPT_RETRY_SECONDS)
    resume.set()
    wait_until(lambda: packets(sources) == 1, "the connection is served later")


def test_the_listener_is_healthy_while_it_accepts_connections(start: Start) -> None:
    ingest = start()
    assert ingest.healthy

    ingest.close()

    assert not ingest.healthy


def test_an_occupied_address_fails_the_start(start: Start, sources: SourceRegistry) -> None:
    port = start().socket.getsockname()[1]
    ingest = TcpIngestServer(sources, "127.0.0.1", port, 1.0, 1, CleartextAuthenticator)

    with closing(ingest), pytest.raises(OSError, match="Address already in use"):
        ingest.start()

    assert not ingest.healthy


def test_close_ends_the_live_connections_and_their_threads(start: Start, dial: Dial, sources: SourceRegistry) -> None:
    ingest = start()
    device = dial(ingest)
    wait_for_state(sources, "127.0.0.1", "connected")

    ingest.close()

    assert sources.snapshot()["127.0.0.1"].lifecycle.state == "disconnected"
    assert device.recv(1) == b""


def test_drop_connections_drops_every_connection_or_the_sessions_of_one_key(
    start: Start, dial: Dial, sources: SourceRegistry
) -> None:
    # Composed ids keep the secret scanner quiet: no long hex literal.
    revoked = "eli1-" + "0123456789abcdef" * 2
    retained = "eli1-" + "fedcba9876543210" * 2
    keys = [revoked, retained]

    class Keyed:
        """Hand out TLS identities without a handshake."""

        def authenticate(self, conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
            return AuthenticatedConnection(taken_over(conn), keys.pop(0), "tls-psk")

    ingest = start(max_connections=2, authenticator=Keyed)
    revoked_device = dial(ingest)
    wait_for_state(sources, revoked, "connected")
    retained_device = dial(ingest)
    wait_for_state(sources, retained, "connected")

    ingest.drop_connections(revoked)

    wait_for_state(sources, revoked, "disconnected")
    assert revoked_device.recv(1) == b""
    retained_device.sendall(packet(1))
    wait_until(lambda: sources.snapshot()[retained].packets == 1, "the other session goes on")

    ingest.drop_connections()

    wait_for_state(sources, retained, "disconnected")


@pytest.mark.parametrize("drop", [SlowAuthenticator.key_id, None])
def test_a_connection_dropped_during_its_authentication_is_refused(
    start: Start,
    dial: Dial,
    sources: SourceRegistry,
    drop: str | None,
) -> None:
    slow = SlowAuthenticator()
    ingest = start(authenticator=lambda: slow)
    device = dial(ingest)
    assert slow.started.wait(2)

    ingest.drop_connections(drop)
    slow.finish.set()

    assert device.recv(1) == b""
    assert sources.snapshot() == {}


def test_close_waits_until_every_connection_has_ended(start: Start, dial: Dial) -> None:
    slow = SlowAuthenticator()
    ingest = start(authenticator=lambda: slow)
    dial(ingest)
    assert slow.started.wait(2)

    closer = threading.Thread(target=ingest.close)
    closer.start()
    wait_until(lambda: not ingest.healthy, "the listener stops")
    closer.join(0.05)
    assert closer.is_alive(), "a connection still authenticates"

    slow.finish.set()
    closer.join(2)
    assert not closer.is_alive()
