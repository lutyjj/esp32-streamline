import asyncio
import struct
from typing import TYPE_CHECKING, Any, cast
from unittest.mock import patch

import pytest
from aiosendspin.clock import RawMonotonicClock
from aiosendspin.models.types import PairMethod, SignalState
from aiosendspin.noise.keys import Identity
from aiosendspin.noise.pairing import PairingAttempt
from aiosendspin.noise.pairing_token import decode_psk_token
from aiosendspin.noise.trust_store import InMemoryClientPairingStore
from aiosendspin.server.roles.source import SourceSignalChangedEvent, SourceStreamStartedEvent
from aiosendspin.server.roles.source.v1 import SourceV1Role
from waiting import eventually

from streamline_bridge.sendspin import publisher as publisher_module
from streamline_bridge.sendspin.packet_feed import Packet
from streamline_bridge.sendspin.publisher import SendspinPublisher, build_client

if TYPE_CHECKING:
    from collections.abc import AsyncIterator

    from aiosendspin.client import SendspinClient
    from sendspin_server import MusicAssistant

SOURCE = "192.0.2.10"
PAYLOAD_BYTES = 256 * 4


def tone(seed: int) -> bytes:
    return b"".join(struct.pack("<hh", seed + frame, -seed - frame) for frame in range(256))


class FakeFeed:
    """Stands in for a leased source: the test pushes the packets the device sent."""

    def __init__(self) -> None:
        self.packets: asyncio.Queue[Packet] = asyncio.Queue()
        self.dropped = 0
        self.closed = False

    async def get(self) -> Packet:
        return await self.packets.get()

    def close(self) -> None:
        self.closed = True


class PublisherHarness:
    """A publisher that dials aiosendspin's own server over a real WebSocket."""

    def __init__(self, assistant: MusicAssistant) -> None:
        self.assistant = assistant
        self.feeds: list[FakeFeed] = []
        self.clock = RawMonotonicClock()
        client = build_client(
            Identity.generate(), f"StreamLine {SOURCE}", InMemoryClientPairingStore(), self.clock, "test"
        )
        self.publisher = SendspinPublisher(SOURCE, assistant.url, client, self._open_feed)

    def _open_feed(self, source: str) -> FakeFeed:
        assert source == SOURCE
        feed = FakeFeed()
        self.feeds.append(feed)
        return feed

    async def pair(self) -> None:
        """Pair the live connection the way Music Assistant's token setup does."""
        self.publisher.start()
        await eventually(lambda: self.publisher.snapshot().connection == "connected")
        await self.pair_again()

    async def pair_again(self) -> None:
        token = decode_psk_token(await self.publisher.create_pairing_token())
        assert token.client_id == self.publisher.client_id
        await self.assistant.server.initiate_pairing(
            token.client_id,
            PairingAttempt(PairMethod.PAIRING_PSK, client_id=token.client_id, pairing_psk=token.pairing_psk),
        )
        await eventually(lambda: self.publisher.snapshot().paired)

    def source_role(self) -> tuple[Any, SourceV1Role]:
        client = self.assistant.server.get_client(self.publisher.client_id)
        assert client is not None
        role = client.role("source@v1")
        assert isinstance(role, SourceV1Role)
        return client, role

    def stream_starts(self, client: Any) -> asyncio.Queue[Any]:
        """Collect the server-side handle of every stream the publisher opens."""
        handles: asyncio.Queue[Any] = asyncio.Queue()
        client.add_event_listener(
            lambda _client, event: (
                handles.put_nowait(event.handle) if isinstance(event, SourceStreamStartedEvent) else None
            )
        )
        return handles

    def signals(self) -> list[SignalState]:
        """Collect the signal changes the server sees from now on."""
        client, _role = self.source_role()
        signals: list[SignalState] = []
        client.add_event_listener(
            lambda _client, event: signals.append(event.signal) if isinstance(event, SourceSignalChangedEvent) else None
        )
        return signals

    @staticmethod
    async def receive(handles: asyncio.Queue[Any], size: int) -> bytes:
        """The first audio the server gets. A stream that a stop overtakes ends without any."""
        received = bytearray()
        async with asyncio.timeout(5):
            while len(received) < size:
                async for chunk, _timestamp in await handles.get():
                    received += chunk
                    if len(received) >= size:
                        break
        return bytes(received[:size])


@pytest.fixture
async def harness(music_assistant: MusicAssistant) -> AsyncIterator[PublisherHarness]:
    harness = PublisherHarness(music_assistant)
    yield harness
    await harness.publisher.close()


async def test_unpaired_source_connects_without_an_enabled_input(harness: PublisherHarness) -> None:
    harness.publisher.start()
    await eventually(lambda: harness.publisher.snapshot().connection == "connected")

    await harness.publisher.report_signal(SignalState.PRESENT)

    snapshot = harness.publisher.snapshot()
    assert not snapshot.paired
    assert not snapshot.input_enabled
    assert snapshot.signal is None


async def test_keeps_dialing_until_the_server_comes_up(harness: PublisherHarness) -> None:
    await harness.assistant.stop()
    harness.publisher.start()
    await asyncio.sleep(0.2)
    assert harness.publisher.snapshot().connection == "connecting"

    await harness.assistant.start()

    await eventually(lambda: harness.publisher.snapshot().connection == "connected")


async def test_pairing_token_enables_the_input_and_reports_the_line_signal(harness: PublisherHarness) -> None:
    await harness.pair()
    signals = harness.signals()

    await harness.publisher.report_signal(SignalState.PRESENT)
    await eventually(lambda: signals[-1:] == [SignalState.PRESENT])
    await harness.publisher.report_signal(SignalState.ABSENT)
    await eventually(lambda: signals[-1:] == [SignalState.ABSENT])

    snapshot = harness.publisher.snapshot()
    assert snapshot.input_enabled
    assert snapshot.signal == "absent"


async def test_server_start_streams_device_packets_and_silence_records(harness: PublisherHarness) -> None:
    await harness.pair()
    await harness.publisher.report_signal(SignalState.PRESENT)
    client, role = harness.source_role()
    handles = harness.stream_starts(client)

    role.request_start()
    await eventually(lambda: harness.feeds)
    feed = harness.feeds[0]
    now = harness.clock.now_us()
    # Ten packets cover two 25 ms Sendspin PCM chunks; the third is a silence record.
    sent = [b"" if index == 2 else tone(index) for index in range(10)]
    for index, payload in enumerate(sent):
        feed.packets.put_nowait(Packet(41 + index, now + index * 5_333, payload))
    expected = b"".join(payload or bytes(PAYLOAD_BYTES) for payload in sent)[: 2 * 1_200 * 4]

    assert await harness.receive(handles, len(expected)) == expected
    assert harness.publisher.snapshot().streaming

    role.request_stop()
    await eventually(lambda: feed.closed)
    await eventually(lambda: not harness.publisher.snapshot().streaming)


async def test_a_start_right_after_a_stop_opens_a_new_stream(harness: PublisherHarness) -> None:
    await harness.pair()
    await harness.publisher.report_signal(SignalState.PRESENT)
    client, role = harness.source_role()
    handles = harness.stream_starts(client)
    role.request_start()
    await eventually(lambda: harness.feeds)

    # Music Assistant moves a playing input by stopping and starting it at once.
    role.request_stop()
    role.request_start()
    await eventually(lambda: len(harness.feeds) == 2)
    now = harness.clock.now_us()
    sent = [tone(100 + index) for index in range(10)]
    for index, payload in enumerate(sent):
        harness.feeds[1].packets.put_nowait(Packet(index, now + index * 5_333, payload))

    assert harness.feeds[0].closed
    assert await harness.receive(handles, 1_200 * 4) == b"".join(sent)[: 1_200 * 4]


async def test_pairing_again_reports_the_signal_to_the_reactivated_input(harness: PublisherHarness) -> None:
    await harness.pair()
    signals = harness.signals()
    await harness.publisher.report_signal(SignalState.PRESENT)
    await eventually(lambda: signals[-1:] == [SignalState.PRESENT])
    signals.clear()

    await harness.pair_again()

    await eventually(lambda: signals == [SignalState.PRESENT])
    assert harness.publisher.snapshot().input_enabled


async def test_capture_older_than_the_backlog_bound_is_dropped_and_streaming_resumes(harness: PublisherHarness) -> None:
    await harness.pair()
    await harness.publisher.report_signal(SignalState.PRESENT)
    client, role = harness.source_role()
    handles = harness.stream_starts(client)
    role.request_start()
    await eventually(lambda: harness.feeds)
    feed = harness.feeds[0]
    stalled = harness.clock.now_us() - 1_000_000
    for index in range(10):
        feed.packets.put_nowait(Packet(index, stalled + index * 5_333, tone(index)))
    # The device dropped the packets of a one-second stall; the next ones arrive on time.
    resumed = [tone(500 + index) for index in range(10)]
    for index, payload in enumerate(resumed):
        feed.packets.put_nowait(Packet(188 + index, harness.clock.now_us() + index * 5_333, payload))

    assert await harness.receive(handles, 1_200 * 4) == b"".join(resumed)[: 1_200 * 4]


class FakeConnection:
    def __init__(self) -> None:
        self.connected = True
        self.stream_active = True

    def is_source_stream_active(self) -> bool:
        return self.stream_active


class FakeCapture:
    def __init__(self) -> None:
        self.started = False
        self.stopped = False

    async def start(self) -> None:
        self.started = True

    async def feed(self, _payload: bytes, _timestamp: int) -> None:
        pass

    async def stop(self) -> None:
        self.stopped = True


class StreamingClient:
    def __init__(self, connection: FakeConnection) -> None:
        self.identity = Identity.generate()
        self.client_name = f"StreamLine {SOURCE}"
        self.noise_psk = None
        self._admitted_connection = connection
        self.capture: FakeCapture = FakeCapture()

    def create_source_capture(self, _audio_format: object) -> FakeCapture:
        return self.capture


async def test_stream_ends_when_the_stream_activity_flag_drops() -> None:
    connection = FakeConnection()
    client = StreamingClient(connection)
    feed = FakeFeed()
    publisher = SendspinPublisher(
        SOURCE,
        "ws://192.0.2.30:8927/sendspin",
        cast("SendspinClient", client),
        lambda _source: feed,
    )
    stream = asyncio.create_task(publisher._stream_audio())
    await eventually(lambda: client.capture.started)
    with patch.object(publisher_module, "STREAM_POLL_SECONDS", 0.01):
        # Idle polls while the flag stays up must not end the stream.
        await asyncio.sleep(0.05)
        assert not stream.done()
        # The server ends the stream through server/activate without a
        # delivered stop command; only the activity poll can end it.
        connection.stream_active = False
        await asyncio.wait_for(stream, 5)
    assert client.capture.stopped
    assert feed.closed


class RefusingClient:
    def __init__(self) -> None:
        self.identity = Identity.generate()
        self.client_name = f"StreamLine {SOURCE}"

    def add_server_command_listener(self, _callback: object) -> None:
        pass

    def add_disconnect_listener(self, _callback: object) -> None:
        pass

    async def connect(self, _url: str) -> None:
        raise ConnectionRefusedError("refused")

    async def disconnect(self) -> None:
        pass


async def test_a_failed_dial_names_the_source_and_server(caplog: pytest.LogCaptureFixture) -> None:
    url = "ws://192.0.2.30:8927/sendspin"
    publisher = SendspinPublisher(SOURCE, url, cast("SendspinClient", RefusingClient()), lambda _source: FakeFeed())

    with caplog.at_level("WARNING", "streamline_bridge.sendspin.publisher"):
        publisher.start()
        await eventually(
            lambda: f"Sendspin source {SOURCE} cannot reach {url}, retrying in 1 s: refused" in caplog.messages
        )
        await publisher.close()


# Longer than any test waits, and still an end for a test that fails.
STALL_SECONDS = 5


class StalledCapture(FakeCapture):
    async def stop(self) -> None:
        await asyncio.sleep(STALL_SECONDS)


class UnresponsiveClient(StreamingClient):
    """A client whose server takes no more data, so neither its stream nor its connection ends."""

    def __init__(self) -> None:
        super().__init__(FakeConnection())
        self.capture = StalledCapture()
        self.said_goodbye = False

    async def disconnect(self) -> None:
        self.said_goodbye = True
        await asyncio.sleep(STALL_SECONDS)


async def ignore_a_cancel() -> None:
    try:
        await asyncio.Event().wait()
    finally:
        await asyncio.sleep(STALL_SECONDS)


async def test_close_does_not_wait_on_an_unresponsive_server() -> None:
    client = UnresponsiveClient()
    feed = FakeFeed()
    publisher = SendspinPublisher(
        SOURCE, "ws://192.0.2.30:8927/sendspin", cast("SendspinClient", client), lambda _source: feed
    )
    publisher._runner = asyncio.create_task(ignore_a_cancel())
    publisher._stream = asyncio.create_task(publisher._stream_audio())
    await eventually(lambda: client.capture.started)

    with patch.object(publisher_module, "CLOSE_STEP_SECONDS", 0.05):
        async with asyncio.timeout(2):
            await publisher.close()

    assert publisher._runner.done()
    assert feed.closed
    assert client.said_goodbye
