"""Sources without a playout worker, and devices that connect to them."""

from typing import TYPE_CHECKING, Protocol

from streamline_bridge.pipeline import AudioPipeline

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
