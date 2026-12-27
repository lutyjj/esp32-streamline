"""Sources without a playout worker, devices that connect to them, and the packets that they send."""

from typing import TYPE_CHECKING, Protocol

from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.protocol import DEFAULT_FORMAT, HEADER, MAGIC, VERSION

if TYPE_CHECKING:
    from streamline_bridge.api_models import TransportMode
    from streamline_bridge.sources import SourceConnection, SourceRegistry


def make_pipeline() -> AudioPipeline:
    # A buffer of a fixed size, so no result depends on how fast the packets of a test arrive.
    return AudioPipeline(4, 0.001, 1, 1.0, start_worker=False, max_playout_buffer_seconds=0.001)


class Connect(Protocol):
    """What the fixture ``connect`` does."""

    def __call__(
        self,
        sources: SourceRegistry,
        key: str,
        *,
        peer_ip: str | None = None,
        transport: TransportMode = "cleartext",
    ) -> SourceConnection: ...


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
