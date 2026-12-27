"""Fixtures that several test modules use."""

import socket
from typing import TYPE_CHECKING

import pytest
from clocks import FakeTime, fixed_date
from sendspin_server import MusicAssistant, running_music_assistant
from source_fixtures import Connect, make_pipeline

from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.sources import Source, SourceConnection, SourceRegistry

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Iterator
    from pathlib import Path

    from streamline_bridge.api_models import TransportMode


@pytest.fixture
def clock() -> FakeTime:
    return FakeTime()


@pytest.fixture
def connect(request: pytest.FixtureRequest) -> Connect:
    """Connect a device that sends nothing by itself, until the test ends."""

    def connect(
        sources: SourceRegistry, key: str, *, peer_ip: str | None = None, transport: TransportMode = "cleartext"
    ) -> SourceConnection:
        conn, device = socket.socketpair()
        request.addfinalizer(device.close)
        request.addfinalizer(conn.close)
        connection = sources.connect(key, conn, peer_ip=peer_ip, transport=transport)
        request.addfinalizer(connection.close)
        return connection

    return connect


@pytest.fixture
def sources() -> SourceRegistry:
    return SourceRegistry(make_pipeline, max_sources=2)


@pytest.fixture
def source(connect: Connect, sources: SourceRegistry) -> Source:
    """A device that is connected."""
    return connect(sources, "192.0.2.10").source


@pytest.fixture
def recording_store(tmp_path: Path) -> RecordingStore:
    return RecordingStore(tmp_path, now=fixed_date)


@pytest.fixture
def recordings(sources: SourceRegistry, recording_store: RecordingStore) -> Iterator[RecordingService]:
    service = RecordingService(sources, recording_store)
    yield service
    service.shutdown()


@pytest.fixture
async def music_assistant() -> AsyncIterator[MusicAssistant]:
    async with running_music_assistant() as assistant:
        yield assistant
