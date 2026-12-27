import asyncio
import socket
import threading
from contextlib import AsyncExitStack
from typing import TYPE_CHECKING, Any
from unittest.mock import patch

import pytest
from aiosendspin.clock import ManualClock
from aiosendspin.models.types import PairMethod, SignalState
from aiosendspin.noise.pairing import PairingAttempt
from aiosendspin.noise.pairing_token import decode_psk_token
from aiosendspin.server.roles.source import SourceStreamStartedEvent
from aiosendspin.server.roles.source.v1 import SourceV1Role
from waiting import eventually

from streamline_bridge.api_models import SourceLifecycle, SourceSnapshot
from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.refusal import RefusedError
from streamline_bridge.sendspin.identity import SendspinIdentityStore
from streamline_bridge.sendspin.packet_feed import PacketFeed
from streamline_bridge.sendspin.publisher import SendspinPublisher
from streamline_bridge.sendspin.service import SendspinService, line_signal
from streamline_bridge.sources import SourceRegistry

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable, Callable
    from pathlib import Path

    from aiosendspin.noise.keys import Identity
    from clocks import FakeTime
    from sendspin_server import MusicAssistant
    from source_fixtures import Connect

    from streamline_bridge.api_models import SendspinSourceSnapshot, Signal, SourceState

SOURCE = "192.0.2.10"
AUDIO = b"\x01\x00\x02\x00" * 256


def make_registry(now: Callable[[], float] = lambda: 0.0, allowed: frozenset[str] = frozenset()) -> SourceRegistry:
    return SourceRegistry(
        lambda: AudioPipeline(64, 0.001, 1, 1.0, start_worker=False),
        max_sources=4,
        allowed=allowed,
        eviction_idle_seconds=10.0,
        now=now,
    )


def test_only_a_connected_source_with_audio_reports_a_signal() -> None:
    def source(state: SourceState, signal: Signal | None) -> SourceSnapshot:
        return SourceSnapshot.model_construct(signal=signal, lifecycle=SourceLifecycle.model_construct(state=state))

    assert line_signal(source("connected", "present")) == SignalState.PRESENT
    assert line_signal(source("connected", "absent")) == SignalState.ABSENT
    assert line_signal(source("connected", None)) == SignalState.ABSENT
    assert line_signal(source("disconnected", "present")) == SignalState.ABSENT


async def test_queues_accepted_packets_and_releases_its_lease() -> None:
    registry = make_registry()
    conn, device = socket.socketpair()
    connection = registry.connect(SOURCE, conn)
    feed = PacketFeed(registry.lease(SOURCE, "sendspin"), ManualClock(7), capacity=2)

    for sequence in range(3):
        connection.ingest(sequence, AUDIO)
    packets = [await feed.get(), await feed.get()]

    assert [(packet.sequence, packet.arrival_us) for packet in packets] == [(1, 7), (2, 7)]
    assert feed.dropped == 1
    assert registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 1
    feed.close()
    connection.ingest(3, AUDIO)
    await asyncio.sleep(0)
    assert registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 0
    connection.close()
    conn.close()
    device.close()


@pytest.fixture
def registry(clock: FakeTime) -> SourceRegistry:
    return make_registry(clock)


type MakeService = Callable[[SourceRegistry], SendspinService]


@pytest.fixture
def make_service(tmp_path: Path, music_assistant: MusicAssistant) -> MakeService:
    return lambda registry: SendspinService(registry, music_assistant.url, SendspinIdentityStore(tmp_path), "test")


type StartService = Callable[[SourceRegistry], Awaitable[SendspinService]]


@pytest.fixture
async def start_service(make_service: MakeService) -> AsyncIterator[StartService]:
    """Start a service that publishes until the test ends."""
    async with AsyncExitStack() as running:

        async def start_service(registry: SourceRegistry) -> SendspinService:
            service = make_service(registry)
            await running.enter_async_context(service.publishing())
            return service

        yield start_service


def published(service: SendspinService) -> list[SendspinSourceSnapshot]:
    return service.snapshot().sources


async def test_publishes_a_connected_source_and_retires_it_on_eviction(
    connect: Connect,
    registry: SourceRegistry,
    start_service: StartService,
    music_assistant: MusicAssistant,
    clock: FakeTime,
) -> None:
    device = connect(registry, SOURCE)
    service = await start_service(registry)

    await eventually(lambda: [s.connection for s in published(service)] == ["connected"])
    client_id = published(service)[0].client_id
    await eventually(lambda: music_assistant.server.get_client(client_id) is not None)

    device.close()
    clock.advance(60.0)
    await eventually(lambda: published(service) == [])
    assert SOURCE not in registry.snapshot()


async def test_an_allowlisted_address_is_not_published_before_a_device_connects(
    connect: Connect,
    start_service: StartService,
    clock: FakeTime,
    tmp_path: Path,
) -> None:
    registry = make_registry(clock, frozenset({SOURCE, "192.0.2.11"}))
    connect(registry, "192.0.2.11")
    service = await start_service(registry)

    await eventually(lambda: [s.source for s in published(service)] == ["192.0.2.11"])
    key_id = "eli1-00112233445566778899aabbccddeeff"
    connect(registry, key_id, peer_ip=SOURCE, transport="tls-psk")

    await eventually(lambda: [s.source for s in published(service)] == ["192.0.2.11", key_id])
    assert not (tmp_path / SOURCE).exists()


async def test_a_failing_publisher_does_not_stop_publishing_other_sources(
    connect: Connect, registry: SourceRegistry, start_service: StartService
) -> None:
    connect(registry, SOURCE)
    with patch.object(SendspinPublisher, "report_signal", side_effect=ValueError("broken publisher")):
        service = await start_service(registry)
        await eventually(lambda: len(published(service)) == 1)
        connect(registry, "192.0.2.11")

        await eventually(lambda: [s.source for s in published(service)] == [SOURCE, "192.0.2.11"])


async def test_the_disk_does_not_hold_the_event_loop(
    connect: Connect, registry: SourceRegistry, start_service: StartService
) -> None:
    writing, written = threading.Event(), threading.Event()
    written_in_time: list[bool] = []
    make_identity = SendspinIdentityStore.identity

    def slow_identity(store: SendspinIdentityStore, source: str) -> Identity:
        writing.set()
        # Only the event loop ends this wait.
        written_in_time.append(written.wait(1))
        return make_identity(store, source)

    connect(registry, SOURCE)
    with patch.object(SendspinIdentityStore, "identity", slow_identity):
        service = await start_service(registry)
        await eventually(writing.is_set)
        written.set()
        await eventually(lambda: published(service))

    assert written_in_time == [True]


async def test_a_source_keeps_its_client_id_across_restarts(
    connect: Connect, registry: SourceRegistry, make_service: MakeService
) -> None:
    async def published_client_id() -> str:
        service = make_service(registry)
        async with service.publishing():
            await eventually(lambda: published(service))
            return published(service)[0].client_id

    connect(registry, SOURCE)

    assert await published_client_id() == await published_client_id()


async def test_pairing_token_requires_a_published_source(start_service: StartService, registry: SourceRegistry) -> None:
    service = await start_service(registry)

    with pytest.raises(RefusedError):
        await service.create_pairing_token(SOURCE)


async def test_streams_the_device_while_music_assistant_listens(
    connect: Connect,
    registry: SourceRegistry,
    start_service: StartService,
    music_assistant: MusicAssistant,
) -> None:
    device = connect(registry, SOURCE)
    service = await start_service(registry)
    await eventually(lambda: published(service))
    await eventually(lambda: published(service)[0].connection == "connected")
    # Music Assistant's token setup: pair the live connection with the pasted token.
    token = decode_psk_token((await service.create_pairing_token(SOURCE)).token)
    await music_assistant.server.initiate_pairing(
        token.client_id,
        PairingAttempt(PairMethod.PAIRING_PSK, client_id=token.client_id, pairing_psk=token.pairing_psk),
    )
    await eventually(lambda: published(service)[0].paired)
    device.ingest(1, AUDIO)
    await eventually(lambda: published(service)[0].signal == "present")
    client = music_assistant.server.get_client(token.client_id)
    assert client is not None
    role = client.role("source@v1")
    assert isinstance(role, SourceV1Role)
    started: asyncio.Future[Any] = asyncio.get_running_loop().create_future()
    client.add_event_listener(
        lambda _client, event: (
            started.set_result(event) if isinstance(event, SourceStreamStartedEvent) and not started.done() else None
        )
    )

    role.request_start()
    await eventually(lambda: registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 1)
    for sequence in range(2, 12):
        device.ingest(sequence, AUDIO)
    handle = (await asyncio.wait_for(started, 5)).handle
    async with asyncio.timeout(5):
        chunk, _timestamp = await anext(aiter(handle))

    assert chunk[: len(AUDIO)] == AUDIO
    role.request_stop()
    await eventually(lambda: registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 0)


async def test_losing_music_assistant_mid_stream_releases_the_source(
    connect: Connect,
    registry: SourceRegistry,
    start_service: StartService,
    music_assistant: MusicAssistant,
) -> None:
    device = connect(registry, SOURCE)
    service = await start_service(registry)
    await eventually(lambda: published(service) and published(service)[0].connection == "connected")
    token = decode_psk_token((await service.create_pairing_token(SOURCE)).token)
    await music_assistant.server.initiate_pairing(
        token.client_id,
        PairingAttempt(PairMethod.PAIRING_PSK, client_id=token.client_id, pairing_psk=token.pairing_psk),
    )
    device.ingest(1, AUDIO)
    await eventually(lambda: published(service)[0].signal == "present")
    client = music_assistant.server.get_client(token.client_id)
    assert client is not None
    role = client.role("source@v1")
    assert isinstance(role, SourceV1Role)
    role.request_start()
    await eventually(lambda: registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 1)

    connection = client.connection
    assert connection is not None
    await connection.disconnect(retry_connection=False)

    await eventually(lambda: registry.snapshot()[SOURCE].lifecycle.sendspin_streams == 0)
