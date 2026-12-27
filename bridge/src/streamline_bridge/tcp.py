"""TCP framing and producer connection adapter."""

import contextlib
import logging
import math
import socket
import threading
import time
from dataclasses import dataclass
from socketserver import BaseRequestHandler, ThreadingTCPServer
from typing import TYPE_CHECKING, Any, Protocol

from streamline_bridge.protocol import HEADER, parse_header
from streamline_bridge.sources import SourceAdmissionError, SourceLease, SourceRegistry

if TYPE_CHECKING:
    from collections.abc import Callable

    from streamline_bridge.api_models import TransportMode
    from streamline_bridge.pipeline import AudioPipeline

logger = logging.getLogger(__name__)

# How long the listener waits after a failed accept, as asyncio does. The connection stays in
# the kernel's queue, so without a pause the listener would try again at once.
ACCEPT_RETRY_SECONDS = 1.0


@dataclass(frozen=True)
class AuthenticatedConnection:
    socket: socket.socket
    source_key: str
    transport: TransportMode


class ConnectionAuthenticator(Protocol):
    def authenticate(self, conn: socket.socket, addr: tuple[str, int]) -> AuthenticatedConnection: ...


class CleartextAuthenticator:
    def authenticate(self, conn: socket.socket, addr: tuple[str, int]) -> AuthenticatedConnection:
        return AuthenticatedConnection(conn, addr[0], "cleartext")


def recv_exact(conn: socket.socket, size: int, *, allow_eof: bool = False, allow_idle: bool = False) -> bytes | None:
    """Read a complete frame portion, distinguishing clean EOF from truncation."""
    chunks: list[bytes] = []
    remaining = size
    while remaining:
        try:
            chunk = conn.recv(remaining)
        except TimeoutError as exc:
            # A socket read deadline has no errno. Kernel ETIMEDOUT means the
            # peer failed its keepalive probes and must close even while quiet.
            if allow_idle and remaining == size and exc.errno is None:
                continue
            raise
        if not chunk:
            received = size - remaining
            if allow_eof and received == 0:
                return None
            raise ValueError(f"truncated frame: received {received} of {size} bytes")
        chunks.append(chunk)
        remaining -= len(chunk)
    return b"".join(chunks)


def receive_source(
    lease: SourceLease[AudioPipeline],
    conn: socket.socket,
    addr: tuple[str, int],
) -> None:
    """Receive framed packets, allowing established producers to gate silence."""
    source = lease.source
    with conn:
        source.hub.note_tcp_connect()
        established = False
        try:
            while True:
                header = recv_exact(conn, HEADER.size, allow_eof=True, allow_idle=established)
                if header is None:
                    return
                try:
                    seq, _, _, payload_bytes = parse_header(header)
                except ValueError as exc:
                    raise ValueError(f"bad header from {addr[0]}:{addr[1]}: {exc}") from exc
                payload = recv_exact(conn, payload_bytes)
                if payload is None or not lease.ingest(seq, payload):
                    return
                established = True
        except (OSError, ValueError) as exc:
            if lease.is_active():
                source.hub.note_tcp_error()
                logger.warning("tcp drop from %s:%s: %s", addr[0], addr[1], exc)
        finally:
            lease.close()
            source.hub.note_tcp_disconnect()
            logger.info("source %s:%s disconnected", addr[0], addr[1])


@dataclass
class LiveConnection:
    """A connection of the listener, from its accept until its thread ends."""

    socket: socket.socket
    # The key of an authenticated TLS session.
    key_id: str | None = None
    authenticating: bool = True
    dropped: bool = False


class ProducerHandler(BaseRequestHandler):
    """Authenticate the connection of a device, then receive its packets until it ends."""

    server: TcpIngestServer

    def handle(self) -> None:
        self.request.settimeout(self.server.idle_timeout_seconds)
        try:
            connection = self.server.authenticator().authenticate(self.request, self.client_address)
            with connection.socket as stream:
                self.server.note_authenticated(self.request, connection)
                lease = self.server.sources.lease_producer(
                    connection.source_key, stream, peer_ip=self.client_address[0], transport=connection.transport
                )
                logger.info("source %s connected over %s", lease.key, connection.transport)
                receive_source(lease, stream, self.client_address)
        except (OSError, ValueError, SourceAdmissionError) as exc:
            logger.warning("rejected producer connection from %s: %s", self.client_address[0], exc)


class TcpIngestServer(ThreadingTCPServer):
    """Accept the connections of the devices, and receive each in its own thread.

    ``authenticator`` names what authenticates a connection that arrives now.
    """

    allow_reuse_address = True
    request_queue_size = socket.SOMAXCONN
    # `close` waits for the connections, not for threads: one that failed to start never ends.
    daemon_threads = True

    def __init__(
        self,
        sources: SourceRegistry[AudioPipeline],
        bind: str,
        port: int,
        idle_timeout_seconds: float,
        max_connections: int,
        authenticator: Callable[[], ConnectionAuthenticator],
    ) -> None:
        super().__init__((bind, port), ProducerHandler, bind_and_activate=False)
        self.sources = sources
        self.idle_timeout_seconds = idle_timeout_seconds
        self.authenticator = authenticator
        self._max_connections = max_connections
        self._connections: dict[socket.socket, LiveConnection] = {}
        self._changed = threading.Condition()
        self._accepting = threading.Thread(target=self.serve_forever, name="pcm-listener", daemon=True)

    @property
    def healthy(self) -> bool:
        return self._accepting.is_alive()

    def start(self) -> None:
        """Bind the address, so that a caller learns of a failure, then accept connections."""
        self.server_bind()
        self.server_activate()
        self._accepting.start()
        logger.info("listening for ESP32 TCP on %s:%s", *self.server_address[:2])

    def close(self) -> None:
        """Close the listener and the connections, and wait until each has released its source."""
        if self._accepting.is_alive():
            self.shutdown()
            self._accepting.join()
        self.close_producers()
        with self._changed:
            self._changed.wait_for(lambda: not self._connections)
        self.server_close()

    def close_producers(self, source_key: str | None = None) -> None:
        """Drop the live connections: all of them, or only the TLS sessions of one key.

        A connection that still authenticates may use that key, so it goes too.
        """
        with self._changed:
            for connection in self._connections.values():
                if source_key is None or connection.authenticating or connection.key_id == source_key:
                    connection.dropped = True
                    with contextlib.suppress(OSError):
                        connection.socket.shutdown(socket.SHUT_RDWR)

    def note_authenticated(self, request: socket.socket, authenticated: AuthenticatedConnection) -> None:
        """Take over the socket of the TLS session, unless the connection was dropped meanwhile."""
        with self._changed:
            connection = self._connections[request]
            if connection.dropped:
                raise ValueError("the bridge dropped the connection during its authentication")
            connection.socket = authenticated.socket
            connection.key_id = authenticated.source_key if authenticated.transport == "tls-psk" else None
            connection.authenticating = False

    def server_bind(self) -> None:
        """Bind the listener, whose options every connection inherits."""
        keepalive_seconds = max(1, math.ceil(self.idle_timeout_seconds))
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPIDLE, keepalive_seconds)
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPINTVL, keepalive_seconds)
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPCNT, 3)
        super().server_bind()

    def get_request(self) -> tuple[socket.socket, Any]:
        try:
            return super().get_request()
        except OSError as exc:
            logger.warning("cannot accept a connection: %s", exc)
            time.sleep(ACCEPT_RETRY_SECONDS)
            raise

    def verify_request(self, request: Any, client_address: Any) -> bool:
        with self._changed:
            if len(self._connections) < self._max_connections:
                self._connections[request] = LiveConnection(request)
                return True
        logger.warning("rejected TCP source %s:%s: connection limit reached", *client_address)
        return False

    def close_request(self, request: Any) -> None:
        super().close_request(request)
        with self._changed:
            self._connections.pop(request, None)
            self._changed.notify_all()
