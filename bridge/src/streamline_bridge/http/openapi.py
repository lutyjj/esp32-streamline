"""Generate the checked bridge OpenAPI artifact from the runtime app."""

import json
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from streamline_bridge.http import Services, make_app
from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.sources import SourceRegistry
from streamline_bridge.transport import DEFAULT_PORT, TransportControl, TransportStateStore


def make_pipeline() -> AudioPipeline:
    return AudioPipeline(4, 0.001, 1, 1.0, start_worker=False)


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit("usage: python -m streamline_bridge.http.openapi <output.json>")
    sources = SourceRegistry(make_pipeline, max_sources=1)
    with TemporaryDirectory() as data:
        recordings = RecordingService(sources, RecordingStore(Path(data)))
        transport = TransportControl(TransportStateStore(Path(data) / "transport.json"), port=DEFAULT_PORT)
        services = Services(version="spec", sources=sources, recordings=recordings, transport=transport)
        document = make_app(services).openapi()
    output = json.dumps(document, indent=2, sort_keys=True) + "\n"
    Path(sys.argv[1]).write_text(output, encoding="utf-8")


if __name__ == "__main__":
    main()
