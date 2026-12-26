"""HTTP client queues for one playout pipeline."""

from __future__ import annotations

import asyncio
import contextlib
import itertools
import threading
import time
from dataclasses import asdict, dataclass
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import AsyncGenerator, Generator

MAX_BATCH_CHUNKS = 64


@dataclass
class ClientStats:
    id: int
    remote_addr: str
    path: str
    connected_at: float
    bytes_sent: int = 0
    chunks_sent: int = 0
    batches_sent: int = 0
    queue_drops: int = 0
    last_write_at: float | None = None


@dataclass
class ClientStream:
    """One client's bounded queue, read on the event loop that connected it."""

    stats: ClientStats
    queue: asyncio.Queue[bytes]
    loop: asyncio.AbstractEventLoop

    async def batches(self) -> AsyncGenerator[bytes]:
        """Join queued chunks into short writes until the stream ends."""
        with contextlib.suppress(asyncio.QueueShutDown):
            while True:
                chunks = [await self.queue.get()]
                while len(chunks) < MAX_BATCH_CHUNKS and not self.queue.empty():
                    chunks.append(self.queue.get_nowait())
                body = b"".join(chunks)
                yield body
                self.stats.bytes_sent += len(body)
                self.stats.chunks_sent += len(chunks)
                self.stats.batches_sent += 1
                self.stats.last_write_at = time.time()


class ClientFanout:
    """Fan out playout chunks and evict clients that cannot consume them.

    Playout publishes from its own thread, so chunks reach a client's queue
    through its event loop. A stream ends when its queue shuts down.
    """

    def __init__(self, max_client_chunks: int) -> None:
        self._max_client_chunks = max_client_chunks
        self._lock = threading.Lock()
        self._clients: dict[int, ClientStream] = {}
        self._client_ids = itertools.count(1)
        self._slow_clients = 0

    @contextlib.contextmanager
    def connect(self, remote_addr: str, path: str) -> Generator[ClientStream]:
        """Queue playout for one client on the running event loop."""
        client_id = next(self._client_ids)
        stream = ClientStream(
            ClientStats(client_id, remote_addr, path, time.time()),
            asyncio.Queue(self._max_client_chunks),
            asyncio.get_running_loop(),
        )
        with self._lock:
            self._clients[client_id] = stream
        try:
            yield stream
        finally:
            with self._lock:
                self._clients.pop(client_id, None)

    def close(self) -> None:
        """End every client stream without counting it as a slow client."""
        with self._lock:
            for stream in self._clients.values():
                stream.loop.call_soon_threadsafe(stream.queue.shutdown, True)
            self._clients.clear()

    def publish(self, payload: bytes) -> None:
        # A connected client keeps its event loop open, so the lock covers the calls.
        with self._lock:
            for stream in self._clients.values():
                stream.loop.call_soon_threadsafe(self._enqueue, stream, payload)

    def snapshot(self) -> dict[str, object]:
        with self._lock:
            return {
                "clients": len(self._clients),
                "client_buffer_chunks": self._max_client_chunks,
                "client_queue_drops": self._slow_clients,
                "slow_clients": self._slow_clients,
                "client_streams": [
                    asdict(stream.stats) | {"queue_depth": stream.queue.qsize()} for stream in self._clients.values()
                ],
            }

    def _enqueue(self, stream: ClientStream, payload: bytes) -> None:
        try:
            stream.queue.put_nowait(payload)
        except asyncio.QueueFull:
            stream.queue.shutdown(immediate=True)
            with self._lock:
                self._slow_clients += 1
                self._clients.pop(stream.stats.id, None)
        except asyncio.QueueShutDown:
            pass  # The stream ended after this chunk was published.
