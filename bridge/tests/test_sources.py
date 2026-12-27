import threading
from http import HTTPStatus
from typing import TYPE_CHECKING, get_args

import pytest
from source_fixtures import Connect, make_pipeline

from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.refusal import RefusedError
from streamline_bridge.sources import ConsumerKind, SourceAdmissionError, SourceRegistry

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

    from clocks import FakeTime

    from streamline_bridge.sources import Source, SourceConnection

ADDRESS = "192.0.2.10"
OTHER_ADDRESS = "192.0.2.11"
# Composed ids keep the secret scanner quiet: no long hex literal.
KEY_ID = "eli1-" + "0123456789abcdef" * 2
OTHER_KEY_ID = "eli1-" + "fedcba9876543210" * 2
THIRD_KEY_ID = "eli1-" + "00112233" * 4
AUDIO = bytes(DEFAULT_FORMAT.payload_bytes)


@pytest.fixture
def make_registry(request: pytest.FixtureRequest, clock: FakeTime) -> Callable[..., SourceRegistry]:
    def make_registry(max_sources: int = 2, allowed: frozenset[str] = frozenset()) -> SourceRegistry:
        registry = SourceRegistry(make_pipeline, max_sources, allowed, eviction_idle_seconds=10.0, now=clock)
        request.addfinalizer(registry.close)
        return registry

    return make_registry


def connect_tls(connect: Connect, registry: SourceRegistry, key_id: str, peer_ip: str = ADDRESS) -> SourceConnection:
    return connect(registry, key_id, peer_ip=peer_ip, transport="tls-psk")


def visit(connect: Connect, registry: SourceRegistry, address: str) -> Source:
    """Connect a device and end its connection."""
    connection = connect(registry, address)
    connection.close()
    return connection.source


def visit_tls(connect: Connect, registry: SourceRegistry, key_id: str, peer_ip: str = ADDRESS) -> Source:
    connection = connect_tls(connect, registry, key_id, peer_ip)
    connection.close()
    return connection.source


def test_bare_stream_lease_is_adopted_atomically_by_the_first_device(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry()
    with registry.lease(None, "http") as http:
        connection = connect(registry, ADDRESS)

        assert connection.source is http.source
        assert registry.snapshot().keys() == {ADDRESS}


def test_a_new_connection_takes_over_from_the_old_one(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry()
    first = connect(registry, ADDRESS)
    first.ingest(7, AUDIO)
    second = connect(registry, ADDRESS)

    assert not first.ingest(8, AUDIO)
    assert second.ingest(0, AUDIO)
    assert second.source.pipeline.snapshot().last_seq == 0
    assert first.socket.fileno() == -1, "the bridge closes the old connection"

    first.close()
    assert second.is_current()
    assert registry.snapshot()[ADDRESS].lifecycle.state == "connected"


def test_reconnect_before_expiry_preserves_pipeline(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry()
    first = visit(connect, registry, ADDRESS)
    clock.advance(9.0)

    assert connect(registry, ADDRESS).source is first


def test_disconnected_dynamic_source_is_evicted_and_admission_recovers_after_ip_churn(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(max_sources=2)
    visit(connect, registry, ADDRESS)
    visit(connect, registry, OTHER_ADDRESS)
    with pytest.raises(SourceAdmissionError):
        visit(connect, registry, "192.0.2.12")
    clock.advance(10.0)

    assert visit(connect, registry, "192.0.2.12").key == "192.0.2.12"


def test_atomic_consumer_lease_prevents_eviction_after_selection(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry()
    source = visit(connect, registry, ADDRESS)
    clock.advance(9.0)

    with registry.lease(ADDRESS, "http") as lease:
        clock.advance(20.0)

        assert lease.source is source
        assert ADDRESS in registry.snapshot()


def test_every_claim_on_a_source_prevents_its_eviction(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry()
    connection = connect(registry, ADDRESS)
    clock.advance(20.0)
    assert registry.snapshot()[ADDRESS].lifecycle.idle_seconds == 0.0
    connection.close()

    with registry.lease(ADDRESS, "http"):
        clock.advance(20.0)
        assert registry.snapshot()[ADDRESS].lifecycle.http_clients == 1
    with registry.lease(ADDRESS, "recording"):
        clock.advance(20.0)
        assert registry.snapshot()[ADDRESS].lifecycle.recording_sessions == 1
    with registry.lease(ADDRESS, "sendspin"):
        clock.advance(20.0)
        assert registry.snapshot()[ADDRESS].lifecycle.sendspin_streams == 1

    clock.advance(4.0)
    lifecycle = registry.snapshot()[ADDRESS].lifecycle
    assert (lifecycle.http_clients, lifecycle.recording_sessions, lifecycle.sendspin_streams) == (0, 0, 0)
    assert lifecycle.idle_seconds == 4.0
    clock.advance(6.0)
    assert ADDRESS not in registry.snapshot()


def test_allowlisted_source_remains_addressable_before_connection(
    make_registry: Callable[..., SourceRegistry], clock: FakeTime
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    clock.advance(100.0)
    lifecycle = registry.snapshot()[ADDRESS].lifecycle
    assert lifecycle.state == "allowlisted"
    assert lifecycle.admission == "allowlisted"
    assert lifecycle.peer_ip == ADDRESS
    assert not lifecycle.dynamic

    with registry.lease(ADDRESS, "http") as lease:
        assert lease.key == ADDRESS


def test_identified_snapshot_omits_placeholder_slots(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    unlisted = make_registry()
    with unlisted.lease(None, "http"):
        assert unlisted.identified_snapshot() == {}
    registry = make_registry(1, frozenset({ADDRESS}))
    with registry.lease(None, "http"):
        assert registry.identified_snapshot() == {}

    visit_tls(connect, registry, KEY_ID)

    assert registry.identified_snapshot().keys() == {KEY_ID}


def test_an_identified_address_stays_published_until_another_key_adopts_it(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    visit(connect, registry, ADDRESS)
    clock.advance(100.0)
    assert registry.identified_snapshot()[ADDRESS].lifecycle.state == "allowlisted"

    visit_tls(connect, registry, KEY_ID)

    assert registry.identified_snapshot().keys() == {KEY_ID}


def test_an_allowlisted_address_is_selectable_again_after_its_adopting_key_is_evicted(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    visit_tls(connect, registry, KEY_ID)
    clock.advance(10.0)

    with registry.lease(ADDRESS, "http") as lease:
        assert lease.key == ADDRESS
    assert registry.snapshot().keys() == {ADDRESS}


def test_an_adopted_address_comes_back_even_after_its_key_moves_to_another_address(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
    visit_tls(connect, registry, KEY_ID, ADDRESS)
    visit_tls(connect, registry, KEY_ID, OTHER_ADDRESS)
    clock.advance(10.0)

    assert registry.snapshot().keys() == {ADDRESS, OTHER_ADDRESS}
    with registry.lease(ADDRESS, "http") as lease:
        assert lease.key == ADDRESS


def test_a_cleartext_reconnect_does_not_take_a_source_that_owes_another_address(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
    visit_tls(connect, registry, KEY_ID, ADDRESS)
    visit_tls(connect, registry, OTHER_KEY_ID, OTHER_ADDRESS)
    visit_tls(connect, registry, KEY_ID, OTHER_ADDRESS)
    visit(connect, registry, OTHER_ADDRESS)
    clock.advance(10.0)

    assert registry.snapshot().keys() == {ADDRESS, OTHER_ADDRESS}


def test_a_new_key_can_take_over_a_source_that_owes_another_address(
    make_registry: Callable[..., SourceRegistry], connect: Connect, clock: FakeTime
) -> None:
    registry = make_registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
    visit_tls(connect, registry, KEY_ID, ADDRESS)
    visit_tls(connect, registry, KEY_ID, OTHER_ADDRESS)
    with registry.lease(OTHER_ADDRESS, "http"):
        assert visit_tls(connect, registry, THIRD_KEY_ID, OTHER_ADDRESS).key == THIRD_KEY_ID
    clock.advance(10.0)

    assert registry.snapshot().keys() == {ADDRESS, OTHER_ADDRESS}


def test_status_exposes_pending_and_disconnected_lifecycle_states(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry()
    with registry.lease(None, "http"):
        assert registry.snapshot()["pending"].lifecycle.state == "pending"

    visit(connect, registry, ADDRESS)

    assert registry.snapshot()[ADDRESS].lifecycle.state == "disconnected"


def test_source_selection_errors_remain_compatible(make_registry: Callable[..., SourceRegistry]) -> None:
    registry = make_registry()
    with pytest.raises(RefusedError) as malformed:
        registry.lease("bridge.local", "http")
    with pytest.raises(RefusedError) as missing:
        registry.lease(ADDRESS, "http")
    assert malformed.value.status == HTTPStatus.BAD_REQUEST
    assert missing.value.status == HTTPStatus.NOT_FOUND


def test_authenticated_identity_is_dynamic_while_peer_admission_is_allowlisted(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    connect_tls(connect, registry, KEY_ID)

    lifecycle = registry.snapshot()[KEY_ID].lifecycle
    assert lifecycle.peer_ip == ADDRESS
    assert lifecycle.transport == "tls-psk"
    assert lifecycle.admission == "allowlisted"
    assert lifecycle.dynamic


def test_one_slot_key_rotation_reuses_an_eligible_disconnected_identity(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    first = visit_tls(connect, registry, KEY_ID)

    second = connect_tls(connect, registry, OTHER_KEY_ID)

    assert second.source is first
    assert registry.snapshot().keys() == {OTHER_KEY_ID}


def test_distinct_tls_identities_from_one_peer_use_available_slots(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(2, frozenset({ADDRESS}))

    assert visit_tls(connect, registry, KEY_ID) is not visit_tls(connect, registry, OTHER_KEY_ID)
    assert registry.snapshot().keys() == {KEY_ID, OTHER_KEY_ID}


@pytest.mark.parametrize("consumer", [None, *get_args(ConsumerKind)])
def test_active_identity_claims_block_one_slot_key_rotation(
    make_registry: Callable[..., SourceRegistry], connect: Connect, consumer: ConsumerKind | None
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    visit_tls(connect, registry, KEY_ID)
    claim = registry.lease(KEY_ID, consumer) if consumer else connect_tls(connect, registry, KEY_ID)

    with pytest.raises(SourceAdmissionError):
        connect_tls(connect, registry, OTHER_KEY_ID)
    assert claim.source.key == KEY_ID

    claim.close()
    connect_tls(connect, registry, OTHER_KEY_ID)


def test_active_allowlisted_http_source_is_not_rekeyed_at_capacity(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    with registry.lease(ADDRESS, "http") as http:
        with pytest.raises(SourceAdmissionError):
            connect_tls(connect, registry, KEY_ID)

        assert http.key == ADDRESS
        assert registry.snapshot().keys() == {ADDRESS}


@pytest.mark.parametrize("capacity", [1, 2])
def test_bare_listener_receives_tls_source_after_allowlisted_startup(
    make_registry: Callable[..., SourceRegistry], connect: Connect, capacity: int
) -> None:
    registry = make_registry(capacity, frozenset({ADDRESS}))
    with registry.lease(None, "http") as listener:
        connection = connect_tls(connect, registry, KEY_ID)

        assert listener.source is connection.source
        assert connection.ingest(0, AUDIO)
        assert listener.pipeline.snapshot().packets == 1
        assert registry.snapshot().keys() == {KEY_ID}


def test_active_allowlisted_http_source_gets_a_distinct_tls_slot_when_available(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(2, frozenset({ADDRESS}))
    with registry.lease(ADDRESS, "http") as http:
        connection = connect_tls(connect, registry, KEY_ID)

        assert http.source is not connection.source
        assert http.key == ADDRESS
        assert registry.snapshot().keys() == {ADDRESS, KEY_ID}


def test_explicit_listener_pins_identity_until_its_lease_closes(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    with registry.lease(None, "http") as bare, registry.lease(ADDRESS, "http") as explicit:
        with pytest.raises(SourceAdmissionError):
            connect_tls(connect, registry, KEY_ID)
        explicit.close()
        explicit.close()

        assert connect_tls(connect, registry, KEY_ID).source is bare.source
        assert registry.snapshot()[KEY_ID].lifecycle.http_clients == 1


def test_allowlist_rejects_an_unlisted_peer_independently_of_identity(
    make_registry: Callable[..., SourceRegistry], connect: Connect
) -> None:
    registry = make_registry(1, frozenset({ADDRESS}))
    with pytest.raises(SourceAdmissionError):
        connect_tls(connect, registry, KEY_ID, OTHER_ADDRESS)


def live_playout_workers() -> int:
    return sum(1 for thread in threading.enumerate() if thread.name == "playout-worker" and thread.is_alive())


@pytest.fixture
def registry(clock: FakeTime) -> Iterator[SourceRegistry]:
    """Its pipelines have playout workers, which must end with their source."""
    registry = SourceRegistry(
        lambda: AudioPipeline(4, 0.001, 1, 1.0), max_sources=2, eviction_idle_seconds=10.0, now=clock
    )
    yield registry
    registry.close()


def churn_one_source(connect: Connect, registry: SourceRegistry, address: str) -> AudioPipeline:
    connection = connect(registry, address)
    connection.close()
    return connection.source.pipeline


def test_worker_count_stays_constant_under_source_churn(
    connect: Connect, registry: SourceRegistry, clock: FakeTime
) -> None:
    baseline = live_playout_workers()
    pipelines = []
    for round_number in range(5):
        pipelines.append(churn_one_source(connect, registry, f"192.0.2.{10 + round_number}"))
        clock.advance(11.0)
        registry.snapshot()  # triggers eviction of the idle source
    for pipeline in pipelines:
        assert pipeline.playout.closed, "eviction closes the evicted pipeline"
    assert live_playout_workers() == baseline, "no playout worker outlives its source"


def test_a_refused_request_closes_the_pipeline_that_expired(
    connect: Connect, registry: SourceRegistry, clock: FakeTime
) -> None:
    pipeline = churn_one_source(connect, registry, "192.0.2.10")
    clock.advance(11.0)

    with pytest.raises(RefusedError):
        registry.lease("192.0.2.10", "http")

    assert pipeline.playout.closed


def test_a_refused_connection_closes_the_pipeline_that_expired(
    connect: Connect, registry: SourceRegistry, clock: FakeTime
) -> None:
    pipeline = churn_one_source(connect, registry, "192.0.2.10")
    clock.advance(11.0)

    with pytest.raises(SourceAdmissionError):
        connect(registry, "bridge.local")

    assert pipeline.playout.closed


def test_registry_close_joins_every_pipeline_worker(connect: Connect, registry: SourceRegistry) -> None:
    baseline = live_playout_workers()
    churn_one_source(connect, registry, "192.0.2.10")
    churn_one_source(connect, registry, "192.0.2.11")
    registry.close()
    assert live_playout_workers() == baseline
    assert registry.snapshot() == {}, "a closed registry holds no sources"


def test_a_closed_pipeline_ends_the_connection_of_its_source(connect: Connect, registry: SourceRegistry) -> None:
    connection = connect(registry, ADDRESS)
    connection.source.pipeline.close()

    assert not connection.ingest(0, AUDIO)
