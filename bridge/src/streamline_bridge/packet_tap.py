"""Non-blocking observers of accepted source packets."""

import logging
import threading
from collections.abc import Callable

logger = logging.getLogger(__name__)

type PacketSink = Callable[[int, bytes], None]


class PacketTapFanout:
    """Publish accepted packets to independently owned non-blocking sinks."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._sinks: dict[int, PacketSink] = {}
        self._next_id = 1

    def register(self, sink: PacketSink) -> int:
        with self._lock:
            sink_id = self._next_id
            self._next_id += 1
            self._sinks[sink_id] = sink
            return sink_id

    def unregister(self, sink_id: int) -> None:
        with self._lock:
            self._sinks.pop(sink_id, None)

    def publish(self, sequence: int, payload: bytes) -> None:
        with self._lock:
            sinks = tuple(self._sinks.items())
        for sink_id, sink in sinks:
            try:
                sink(sequence, payload)
            except Exception:
                logger.exception("packet tap %s failed", sink_id)
                self.unregister(sink_id)
