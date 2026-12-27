"""Shared fixtures for the recording test modules."""

import tempfile
import time
from datetime import UTC, datetime
from pathlib import Path
from typing import TYPE_CHECKING

from source_fixtures import SourceTestCase, make_pipeline

from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.sources import SourceRegistry

if TYPE_CHECKING:
    from streamline_bridge.api_models import RecordingSnapshot


class FixedTime:
    def __init__(self) -> None:
        self.value = datetime(2026, 7, 11, 12, 0, tzinfo=UTC)

    def __call__(self) -> datetime:
        return self.value


def payload(sample: int) -> bytes:
    return sample.to_bytes(2, "little", signed=True) * (DEFAULT_FORMAT.payload_bytes // 2)


class RecordingServiceHarness(SourceTestCase):
    """One connected source, a pinned store, and a running service."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.store = RecordingStore(Path(self.temp.name), now=FixedTime())
        self.sources = SourceRegistry(make_pipeline, max_sources=2)
        self.source = self.connect(self.sources, "192.0.2.10").source
        self.service = RecordingService(self.sources, self.store)
        self.addCleanup(self.service.shutdown)

    def wait_for_saved(self) -> RecordingSnapshot:
        deadline = time.monotonic() + 1
        while time.monotonic() < deadline:
            if saved := self.service.list().saved:
                return saved[0]
            time.sleep(0.01)
        self.fail("recording did not finalize")
        raise AssertionError
