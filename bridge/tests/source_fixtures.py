"""Sources without a playout worker, and devices that connect to them."""

import socket
import unittest
from typing import TYPE_CHECKING

from streamline_bridge.pipeline import AudioPipeline

if TYPE_CHECKING:
    from streamline_bridge.api_models import TransportMode
    from streamline_bridge.sources import SourceConnection, SourceRegistry


def make_pipeline() -> AudioPipeline:
    return AudioPipeline(4, 0.001, 1, 1.0, start_worker=False)


class SourceTestCase(unittest.TestCase):
    def connect(
        self,
        sources: SourceRegistry,
        key: str,
        *,
        peer_ip: str | None = None,
        transport: TransportMode = "cleartext",
    ) -> SourceConnection:
        """Connect a device that sends nothing by itself, until the test ends."""
        conn, device = socket.socketpair()
        self.addCleanup(device.close)
        self.addCleanup(conn.close)
        connection = sources.connect(key, conn, peer_ip=peer_ip, transport=transport)
        self.addCleanup(connection.close)
        return connection
