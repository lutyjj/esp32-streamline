"""Source admission, selection, connection ownership, and eviction lifecycle."""

import contextlib
import socket
import threading
import time
from dataclasses import dataclass, field
from http import HTTPStatus
from typing import TYPE_CHECKING, Literal

from streamline_bridge.api_models import SourceLifecycle, SourceSnapshot
from streamline_bridge.source_identity import parse_source_identity

if TYPE_CHECKING:
    from collections.abc import Callable, Generator

    from streamline_bridge.api_models import SourceState, TransportMode
    from streamline_bridge.pipeline import AudioPipeline

PENDING_KEY = "pending"
ConsumerKind = Literal["http", "recording", "sendspin"]


class SourceSelectionError(Exception):
    def __init__(self, status: HTTPStatus, message: str) -> None:
        super().__init__(message)
        self.status = status
        self.message = message


class SourceAdmissionError(Exception):
    """A connection that the registry refuses."""


@dataclass(eq=False)
class Source:
    key: str
    pipeline: AudioPipeline
    permanent: bool
    # Counts only while the source is not in use.
    idle_since: float
    peer_ip: str = ""
    transport: TransportMode = "cleartext"
    # A device has connected under this key, so the key is a device identity, not a placeholder.
    identified: bool = False
    # The allowlisted address whose permanent slot this source took over; eviction hands it back.
    adopted_address: str | None = None
    connection: SourceConnection | None = None
    consumers: set[SourceLease] = field(default_factory=set)
    # Held while the pipeline takes a packet, so that an older connection cannot feed a new session.
    feeding: threading.Lock = field(default_factory=threading.Lock)

    @property
    def in_use(self) -> bool:
        return self.connection is not None or bool(self.consumers)

    @property
    def held_by_session(self) -> bool:
        """Whether a recording or Sendspin stream session holds this source."""
        return any(lease.kind != "http" for lease in self.consumers)

    def count(self, kind: ConsumerKind) -> int:
        return sum(lease.kind == kind for lease in self.consumers)


class SourceConnection:
    """The connection of a device, which feeds its source until it ends or a newer one replaces it."""

    def __init__(self, registry: SourceRegistry, source: Source, conn: socket.socket) -> None:
        self._registry = registry
        self.source = source
        self.socket = conn

    def ingest(self, seq: int, payload: bytes) -> bool:
        """Admit one packet; ``False`` demands the end of this connection."""
        with self.source.feeding:
            return self.is_current() and self.source.pipeline.ingest(seq, payload)

    def is_current(self) -> bool:
        return self.source.connection is self

    def close(self) -> None:
        self._registry._disconnect(self)


@dataclass(frozen=True, eq=False)
class SourceLease:
    """The claim of one consumer on a source, which stays until the claim is closed."""

    registry: SourceRegistry
    source: Source
    kind: ConsumerKind
    # The consumer named its source, so the source must keep its identity.
    pinned: bool

    @property
    def key(self) -> str:
        return self.source.key

    @property
    def pipeline(self) -> AudioPipeline:
        return self.source.pipeline

    def close(self) -> None:
        self.registry._release(self)

    def __enter__(self) -> SourceLease:
        return self

    def __exit__(self, *_args: object) -> None:
        self.close()


class SourceRegistry:
    """Own bounded source pipelines and their lifecycle state.

    Dynamic sources remain reusable for ``eviction_idle_seconds`` after a TCP
    disconnect. Allowlisted sources are permanent addressable slots. Pending
    bare-WAV requests use a dynamic slot until a device adopts it.
    """

    def __init__(
        self,
        make_pipeline: Callable[[], AudioPipeline],
        max_sources: int,
        allowed: frozenset[str] = frozenset(),
        eviction_idle_seconds: float = 300.0,
        now: Callable[[], float] = time.monotonic,
    ) -> None:
        if max_sources < 1:
            raise ValueError("max_sources must be at least 1")
        if len(allowed) > max_sources:
            raise ValueError("max_sources is smaller than the source allowlist")
        if eviction_idle_seconds <= 0:
            raise ValueError("eviction_idle_seconds must be greater than 0")
        self._make_pipeline = make_pipeline
        self._max_sources = max_sources
        self._allowed = allowed
        self._eviction_idle_seconds = eviction_idle_seconds
        self._now = now
        self._lock = threading.Lock()
        self._sources: dict[str, Source] = {}
        for address in sorted(allowed):
            self._add_locked(address, permanent=True).peer_ip = address

    def connect(
        self,
        key: str,
        conn: socket.socket,
        *,
        peer_ip: str | None = None,
        transport: TransportMode = "cleartext",
    ) -> SourceConnection:
        """Admit an identity, and let this connection feed its source in place of an older one."""
        with self._unexpired_sources():
            source = self._admit_locked(key, peer_ip or key)
            source.peer_ip = peer_ip or key
            source.transport = transport
            source.identified = True
            connection = SourceConnection(self, source, conn)
            with source.feeding:
                previous, source.connection = source.connection, connection
                source.pipeline.reset_source_session()
        if previous is not None:
            with contextlib.suppress(OSError):
                previous.socket.shutdown(socket.SHUT_RDWR)
            with contextlib.suppress(OSError):
                previous.socket.close()
        return connection

    def lease(self, requested: str | None, kind: ConsumerKind) -> SourceLease:
        """Claim the source that a consumer names, or the only one there is."""
        with self._unexpired_sources():
            source = self._select_locked(requested)
            lease = SourceLease(self, source, kind, pinned=requested is not None)
            source.consumers.add(lease)
            return lease

    def close(self) -> None:
        """Retire every source and stop its pipeline for process shutdown."""
        with self._lock:
            retired = tuple(self._sources.values())
            self._sources.clear()
        for source in retired:
            source.pipeline.close()

    def _disconnect(self, connection: SourceConnection) -> None:
        with self._lock:
            if connection.is_current():
                connection.source.connection = None
                connection.source.idle_since = self._now()

    def _release(self, lease: SourceLease) -> None:
        with self._lock:
            if lease in lease.source.consumers:
                lease.source.consumers.remove(lease)
                lease.source.idle_since = self._now()

    def snapshot(self) -> dict[str, SourceSnapshot]:
        return self._snapshot(identified_only=False)

    def identified_snapshot(self) -> dict[str, SourceSnapshot]:
        """Snapshot only the sources a device has connected under.

        A pending slot or an allowlisted address no device has used yet is a
        placeholder: its identity is unknown until a device connects and may
        rename it, so it is left out.
        """
        return self._snapshot(identified_only=True)

    def _snapshot(self, *, identified_only: bool) -> dict[str, SourceSnapshot]:
        with self._unexpired_sources():
            now = self._now()
            return {
                key: self._snapshot_source(source, now)
                for key, source in sorted(self._sources.items())
                if source.identified or not identified_only
            }

    def _is_full_locked(self) -> bool:
        return len(self._sources) >= self._max_sources

    def _add_locked(self, key: str, *, permanent: bool) -> Source:
        source = self._sources[key] = Source(key, self._make_pipeline(), permanent, idle_since=self._now())
        return source

    def _admit_locked(self, key: str, peer: str) -> Source:
        if self._allowed and peer not in self._allowed:
            raise SourceAdmissionError(f"{peer} is not in source_allow")
        try:
            key = parse_source_identity(key)
        except ValueError as exc:
            raise SourceAdmissionError(str(exc)) from exc
        source = self._sources.get(key)
        if source is not None:
            return source
        permanent = key == peer and peer in self._allowed
        source = self._replaceable_locked(peer, permanent=permanent)
        if source is None:
            if self._is_full_locked():
                raise SourceAdmissionError(f"source limit reached (max_sources={self._max_sources})")
            return self._add_locked(key, permanent=permanent)
        del self._sources[source.key]
        if source.permanent:
            source.adopted_address = source.key
        if source.adopted_address == key:
            source.adopted_address = None
        source.key = key
        source.permanent = permanent
        self._sources[key] = source
        return source

    def _replaceable_locked(self, peer: str, *, permanent: bool) -> Source | None:
        """Find the source that a new one from this address takes over, with its pipeline and consumers."""
        for key in (peer, PENDING_KEY, *self._sources):
            source = self._sources.get(key)
            if source is None or source.connection is not None or source.held_by_session:
                continue
            if key == PENDING_KEY:
                return source
            if key == peer and source.permanent:
                if any(lease.pinned for lease in source.consumers):
                    continue
                return source
            if source.permanent or source.peer_ip != peer or source.consumers or not self._is_full_locked():
                continue
            # A source that owes another address keeps the claim only while it stays dynamic.
            if permanent and source.adopted_address not in (None, peer):
                continue
            return source
        return None

    def _select_locked(self, requested: str | None) -> Source:
        if requested is not None:
            return self._select_explicit_locked(requested)
        if not self._sources:
            return self._add_locked(PENDING_KEY, permanent=False)
        if len(self._sources) == 1:
            return next(iter(self._sources.values()))
        available = ", ".join(sorted(self._sources))
        raise SourceSelectionError(
            HTTPStatus.CONFLICT,
            f"multiple sources; request /streamline.wav?source=<source> (available: {available})",
        )

    def _select_explicit_locked(self, requested: str) -> Source:
        try:
            key = parse_source_identity(requested)
        except ValueError as exc:
            raise SourceSelectionError(HTTPStatus.BAD_REQUEST, str(exc)) from None
        source = self._sources.get(key)
        if source is None:
            raise SourceSelectionError(
                HTTPStatus.NOT_FOUND, f"unknown source {key}; connect the device or list it in source_allow"
            )
        return source

    @contextlib.contextmanager
    def _unexpired_sources(self) -> Generator[None]:
        """Hold the lock on the sources, and close those that have expired after it."""
        evicted: list[Source] = []
        try:
            with self._lock:
                evicted = self._evict_expired_locked()
                yield
        finally:
            for source in evicted:
                source.pipeline.close()

    def _evict_expired_locked(self) -> list[Source]:
        """Drop expired sources.

        A source that adopted an allowlisted address hands its slot back.
        """
        now = self._now()
        evicted = [
            source
            for source in self._sources.values()
            if not source.permanent and not source.in_use and now - source.idle_since >= self._eviction_idle_seconds
        ]
        for source in evicted:
            del self._sources[source.key]
            address = source.adopted_address
            if address is not None and address not in self._sources:
                self._add_locked(address, permanent=True).peer_ip = address
        return evicted

    def _snapshot_source(self, source: Source, now: float) -> SourceSnapshot:
        http_clients = source.count("http")
        state: SourceState
        if source.key == PENDING_KEY:
            state = "pending"
        elif source.connection is not None:
            state = "connected"
        elif http_clients:
            state = "http-selected"
        elif source.permanent:
            state = "allowlisted"
        else:
            state = "disconnected"
        lifecycle = SourceLifecycle(
            state=state,
            dynamic=not source.permanent,
            admission="allowlisted" if self._allowed else "open",
            http_clients=http_clients,
            recording_sessions=source.count("recording"),
            sendspin_streams=source.count("sendspin"),
            idle_seconds=0.0 if source.in_use else now - source.idle_since,
            eviction_idle_seconds=self._eviction_idle_seconds if not source.permanent else None,
            peer_ip=source.peer_ip,
            transport=source.transport,
        )
        return SourceSnapshot(**dict(source.pipeline.snapshot()), lifecycle=lifecycle)
