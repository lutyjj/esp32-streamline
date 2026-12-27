"""The bridge's HTTP app on an empty data directory, for the tests that call it."""

from typing import TYPE_CHECKING, Any

from streamline_bridge.http import Services, make_app
from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.transport import DEFAULT_PORT, TransportControl, TransportStateStore

if TYPE_CHECKING:
    from pathlib import Path

    from fastapi import FastAPI

    from streamline_bridge.pipeline import AudioPipeline
    from streamline_bridge.sources import SourceRegistry


def make_test_app(data: Path, sources: SourceRegistry[AudioPipeline], **options: Any) -> FastAPI:
    """Build the app as the bridge does. The options are fields of ``Services``."""
    recordings = RecordingService(sources, RecordingStore(data / "recordings"))
    transport = TransportControl(TransportStateStore(data / "transport.json"), port=DEFAULT_PORT)
    services: dict[str, Any] = {"version": "test", "sources": sources, "recordings": recordings, "transport": transport}
    return make_app(Services(**services | options))
