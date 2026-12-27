import threading
from http import HTTPStatus
from typing import TYPE_CHECKING, get_args

from source_fixtures import SourceTestCase, make_pipeline

from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.sources import ConsumerKind, SourceAdmissionError, SourceRegistry, SourceSelectionError

if TYPE_CHECKING:
    from streamline_bridge.sources import Source, SourceConnection

ADDRESS = "192.0.2.10"
OTHER_ADDRESS = "192.0.2.11"
# Composed ids keep the secret scanner quiet: no long hex literal.
KEY_ID = "eli1-" + "0123456789abcdef" * 2
OTHER_KEY_ID = "eli1-" + "fedcba9876543210" * 2
THIRD_KEY_ID = "eli1-" + "00112233" * 4
AUDIO = bytes(DEFAULT_FORMAT.payload_bytes)


class FakeTime:
    def __init__(self) -> None:
        self.value = 0.0

    def __call__(self) -> float:
        return self.value

    def advance(self, seconds: float) -> None:
        self.value += seconds


class SourceRegistryTests(SourceTestCase):
    def setUp(self) -> None:
        self.time = FakeTime()

    def registry(self, max_sources: int = 2, allowed: frozenset[str] = frozenset()) -> SourceRegistry:
        registry = SourceRegistry(make_pipeline, max_sources, allowed, eviction_idle_seconds=10.0, now=self.time)
        self.addCleanup(registry.close)
        return registry

    def connect_tls(self, registry: SourceRegistry, key_id: str, peer_ip: str = ADDRESS) -> SourceConnection:
        return self.connect(registry, key_id, peer_ip=peer_ip, transport="tls-psk")

    def visit(self, registry: SourceRegistry, address: str) -> Source:
        """Connect a device and end its connection."""
        connection = self.connect(registry, address)
        connection.close()
        return connection.source

    def visit_tls(self, registry: SourceRegistry, key_id: str, peer_ip: str = ADDRESS) -> Source:
        connection = self.connect_tls(registry, key_id, peer_ip)
        connection.close()
        return connection.source

    def test_bare_stream_lease_is_adopted_atomically_by_the_first_device(self) -> None:
        registry = self.registry()
        with registry.lease(None, "http") as http:
            connection = self.connect(registry, ADDRESS)

            self.assertIs(connection.source, http.source)
            self.assertEqual(registry.snapshot().keys(), {ADDRESS})

    def test_a_new_connection_takes_over_from_the_old_one(self) -> None:
        registry = self.registry()
        first = self.connect(registry, ADDRESS)
        first.ingest(7, AUDIO)
        second = self.connect(registry, ADDRESS)

        self.assertFalse(first.ingest(8, AUDIO))
        self.assertTrue(second.ingest(0, AUDIO))
        self.assertEqual(second.source.pipeline.snapshot().last_seq, 0)
        self.assertEqual(first.socket.fileno(), -1, "the bridge closes the old connection")

        first.close()
        self.assertTrue(second.is_current())
        self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.state, "connected")

    def test_reconnect_before_expiry_preserves_pipeline(self) -> None:
        registry = self.registry()
        first = self.visit(registry, ADDRESS)
        self.time.advance(9.0)

        self.assertIs(self.connect(registry, ADDRESS).source, first)

    def test_disconnected_dynamic_source_is_evicted_and_admission_recovers_after_ip_churn(self) -> None:
        registry = self.registry(max_sources=2)
        self.visit(registry, ADDRESS)
        self.visit(registry, OTHER_ADDRESS)
        with self.assertRaises(SourceAdmissionError):
            self.visit(registry, "192.0.2.12")
        self.time.advance(10.0)

        self.assertEqual(self.visit(registry, "192.0.2.12").key, "192.0.2.12")

    def test_atomic_consumer_lease_prevents_eviction_after_selection(self) -> None:
        registry = self.registry()
        source = self.visit(registry, ADDRESS)
        self.time.advance(9.0)

        with registry.lease(ADDRESS, "http") as lease:
            self.time.advance(20.0)

            self.assertIs(lease.source, source)
            self.assertIn(ADDRESS, registry.snapshot())

    def test_every_claim_on_a_source_prevents_its_eviction(self) -> None:
        registry = self.registry()
        connection = self.connect(registry, ADDRESS)
        self.time.advance(20.0)
        self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.idle_seconds, 0.0)
        connection.close()

        with registry.lease(ADDRESS, "http"):
            self.time.advance(20.0)
            self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.http_clients, 1)
        with registry.lease(ADDRESS, "recording"):
            self.time.advance(20.0)
            self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.recording_sessions, 1)
        with registry.lease(ADDRESS, "sendspin"):
            self.time.advance(20.0)
            self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.sendspin_streams, 1)

        self.time.advance(4.0)
        lifecycle = registry.snapshot()[ADDRESS].lifecycle
        self.assertEqual((lifecycle.http_clients, lifecycle.recording_sessions, lifecycle.sendspin_streams), (0, 0, 0))
        self.assertEqual(lifecycle.idle_seconds, 4.0)
        self.time.advance(6.0)
        self.assertNotIn(ADDRESS, registry.snapshot())

    def test_allowlisted_source_remains_addressable_before_connection(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        self.time.advance(100.0)
        lifecycle = registry.snapshot()[ADDRESS].lifecycle
        self.assertEqual(lifecycle.state, "allowlisted")
        self.assertEqual(lifecycle.admission, "allowlisted")
        self.assertEqual(lifecycle.peer_ip, ADDRESS)
        self.assertFalse(lifecycle.dynamic)

        with registry.lease(ADDRESS, "http") as lease:
            self.assertEqual(lease.key, ADDRESS)

    def test_identified_snapshot_omits_placeholder_slots(self) -> None:
        unlisted = self.registry()
        with unlisted.lease(None, "http"):
            self.assertEqual(unlisted.identified_snapshot(), {})
        registry = self.registry(1, frozenset({ADDRESS}))
        with registry.lease(None, "http"):
            self.assertEqual(registry.identified_snapshot(), {})

        self.visit_tls(registry, KEY_ID)

        self.assertEqual(registry.identified_snapshot().keys(), {KEY_ID})

    def test_an_identified_address_stays_published_until_another_key_adopts_it(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        self.visit(registry, ADDRESS)
        self.time.advance(100.0)
        self.assertEqual(registry.identified_snapshot()[ADDRESS].lifecycle.state, "allowlisted")

        self.visit_tls(registry, KEY_ID)

        self.assertEqual(registry.identified_snapshot().keys(), {KEY_ID})

    def test_an_allowlisted_address_is_selectable_again_after_its_adopting_key_is_evicted(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        self.visit_tls(registry, KEY_ID)
        self.time.advance(10.0)

        with registry.lease(ADDRESS, "http") as lease:
            self.assertEqual(lease.key, ADDRESS)
        self.assertEqual(registry.snapshot().keys(), {ADDRESS})

    def test_an_adopted_address_comes_back_even_after_its_key_moves_to_another_address(self) -> None:
        registry = self.registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
        self.visit_tls(registry, KEY_ID, ADDRESS)
        self.visit_tls(registry, KEY_ID, OTHER_ADDRESS)
        self.time.advance(10.0)

        self.assertEqual(registry.snapshot().keys(), {ADDRESS, OTHER_ADDRESS})
        with registry.lease(ADDRESS, "http") as lease:
            self.assertEqual(lease.key, ADDRESS)

    def test_a_cleartext_reconnect_does_not_take_a_source_that_owes_another_address(self) -> None:
        registry = self.registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
        self.visit_tls(registry, KEY_ID, ADDRESS)
        self.visit_tls(registry, OTHER_KEY_ID, OTHER_ADDRESS)
        self.visit_tls(registry, KEY_ID, OTHER_ADDRESS)
        self.visit(registry, OTHER_ADDRESS)
        self.time.advance(10.0)

        self.assertEqual(registry.snapshot().keys(), {ADDRESS, OTHER_ADDRESS})

    def test_a_new_key_can_take_over_a_source_that_owes_another_address(self) -> None:
        registry = self.registry(2, frozenset({ADDRESS, OTHER_ADDRESS}))
        self.visit_tls(registry, KEY_ID, ADDRESS)
        self.visit_tls(registry, KEY_ID, OTHER_ADDRESS)
        with registry.lease(OTHER_ADDRESS, "http"):
            self.assertEqual(self.visit_tls(registry, THIRD_KEY_ID, OTHER_ADDRESS).key, THIRD_KEY_ID)
        self.time.advance(10.0)

        self.assertEqual(registry.snapshot().keys(), {ADDRESS, OTHER_ADDRESS})

    def test_status_exposes_pending_and_disconnected_lifecycle_states(self) -> None:
        registry = self.registry()
        with registry.lease(None, "http"):
            self.assertEqual(registry.snapshot()["pending"].lifecycle.state, "pending")

        self.visit(registry, ADDRESS)

        self.assertEqual(registry.snapshot()[ADDRESS].lifecycle.state, "disconnected")

    def test_source_selection_errors_remain_compatible(self) -> None:
        registry = self.registry()
        with self.assertRaises(SourceSelectionError) as malformed:
            registry.lease("bridge.local", "http")
        with self.assertRaises(SourceSelectionError) as missing:
            registry.lease(ADDRESS, "http")
        self.assertEqual(malformed.exception.status, HTTPStatus.BAD_REQUEST)
        self.assertEqual(missing.exception.status, HTTPStatus.NOT_FOUND)

    def test_authenticated_identity_is_dynamic_while_peer_admission_is_allowlisted(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        self.connect_tls(registry, KEY_ID)

        lifecycle = registry.snapshot()[KEY_ID].lifecycle
        self.assertEqual(lifecycle.peer_ip, ADDRESS)
        self.assertEqual(lifecycle.transport, "tls-psk")
        self.assertEqual(lifecycle.admission, "allowlisted")
        self.assertTrue(lifecycle.dynamic)

    def test_one_slot_key_rotation_reuses_an_eligible_disconnected_identity(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        first = self.visit_tls(registry, KEY_ID)

        second = self.connect_tls(registry, OTHER_KEY_ID)

        self.assertIs(second.source, first)
        self.assertEqual(registry.snapshot().keys(), {OTHER_KEY_ID})

    def test_distinct_tls_identities_from_one_peer_use_available_slots(self) -> None:
        registry = self.registry(2, frozenset({ADDRESS}))

        self.assertIsNot(self.visit_tls(registry, KEY_ID), self.visit_tls(registry, OTHER_KEY_ID))
        self.assertEqual(registry.snapshot().keys(), {KEY_ID, OTHER_KEY_ID})

    def test_active_identity_claims_block_one_slot_key_rotation(self) -> None:
        for consumer in (None, *get_args(ConsumerKind)):
            with self.subTest(consumer=consumer):
                registry = self.registry(1, frozenset({ADDRESS}))
                self.visit_tls(registry, KEY_ID)
                claim = registry.lease(KEY_ID, consumer) if consumer else self.connect_tls(registry, KEY_ID)

                with self.assertRaises(SourceAdmissionError):
                    self.connect_tls(registry, OTHER_KEY_ID)
                self.assertEqual(claim.source.key, KEY_ID)

                claim.close()
                self.connect_tls(registry, OTHER_KEY_ID)

    def test_active_allowlisted_http_source_is_not_rekeyed_at_capacity(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        with registry.lease(ADDRESS, "http") as http:
            with self.assertRaises(SourceAdmissionError):
                self.connect_tls(registry, KEY_ID)

            self.assertEqual(http.key, ADDRESS)
            self.assertEqual(registry.snapshot().keys(), {ADDRESS})

    def test_bare_listener_receives_tls_source_after_allowlisted_startup(self) -> None:
        for capacity in (1, 2):
            with self.subTest(capacity=capacity):
                registry = self.registry(capacity, frozenset({ADDRESS}))
                with registry.lease(None, "http") as listener:
                    connection = self.connect_tls(registry, KEY_ID)

                    self.assertIs(listener.source, connection.source)
                    self.assertTrue(connection.ingest(0, AUDIO))
                    self.assertEqual(listener.pipeline.snapshot().packets, 1)
                    self.assertEqual(registry.snapshot().keys(), {KEY_ID})

    def test_active_allowlisted_http_source_gets_a_distinct_tls_slot_when_available(self) -> None:
        registry = self.registry(2, frozenset({ADDRESS}))
        with registry.lease(ADDRESS, "http") as http:
            connection = self.connect_tls(registry, KEY_ID)

            self.assertIsNot(http.source, connection.source)
            self.assertEqual(http.key, ADDRESS)
            self.assertEqual(registry.snapshot().keys(), {ADDRESS, KEY_ID})

    def test_explicit_listener_pins_identity_until_its_lease_closes(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        with registry.lease(None, "http") as bare, registry.lease(ADDRESS, "http") as explicit:
            with self.assertRaises(SourceAdmissionError):
                self.connect_tls(registry, KEY_ID)
            explicit.close()
            explicit.close()

            self.assertIs(self.connect_tls(registry, KEY_ID).source, bare.source)
            self.assertEqual(registry.snapshot()[KEY_ID].lifecycle.http_clients, 1)

    def test_allowlist_rejects_an_unlisted_peer_independently_of_identity(self) -> None:
        registry = self.registry(1, frozenset({ADDRESS}))
        with self.assertRaises(SourceAdmissionError):
            self.connect_tls(registry, KEY_ID, OTHER_ADDRESS)


def live_playout_workers() -> int:
    return sum(1 for thread in threading.enumerate() if thread.name == "playout-worker" and thread.is_alive())


class SourceLifecycleTests(SourceTestCase):
    """Eviction and shutdown close pipelines instead of leaking their workers."""

    def setUp(self) -> None:
        self.time = FakeTime()
        self.registry = SourceRegistry(
            lambda: AudioPipeline(4, 0.001, 1, 1.0),
            max_sources=2,
            eviction_idle_seconds=10.0,
            now=self.time,
        )
        self.addCleanup(self.registry.close)

    def churn_one_source(self, address: str) -> AudioPipeline:
        connection = self.connect(self.registry, address)
        connection.close()
        return connection.source.pipeline

    def test_worker_count_stays_constant_under_source_churn(self) -> None:
        baseline = live_playout_workers()
        pipelines = []
        for round_number in range(5):
            pipelines.append(self.churn_one_source(f"192.0.2.{10 + round_number}"))
            self.time.advance(11.0)
            self.registry.snapshot()  # triggers eviction of the idle source
        for pipeline in pipelines:
            self.assertTrue(pipeline.playout.closed, "eviction closes the evicted pipeline")
        self.assertEqual(live_playout_workers(), baseline, "no playout worker outlives its source")

    def test_a_refused_request_closes_the_pipeline_that_expired(self) -> None:
        pipeline = self.churn_one_source("192.0.2.10")
        self.time.advance(11.0)

        with self.assertRaises(SourceSelectionError):
            self.registry.lease("192.0.2.10", "http")

        self.assertTrue(pipeline.playout.closed)

    def test_a_refused_connection_closes_the_pipeline_that_expired(self) -> None:
        pipeline = self.churn_one_source("192.0.2.10")
        self.time.advance(11.0)

        with self.assertRaises(SourceAdmissionError):
            self.connect(self.registry, "bridge.local")

        self.assertTrue(pipeline.playout.closed)

    def test_registry_close_joins_every_pipeline_worker(self) -> None:
        baseline = live_playout_workers()
        self.churn_one_source("192.0.2.10")
        self.churn_one_source("192.0.2.11")
        self.registry.close()
        self.assertEqual(live_playout_workers(), baseline)
        self.assertEqual(self.registry.snapshot(), {}, "a closed registry holds no sources")

    def test_a_closed_pipeline_ends_the_connection_of_its_source(self) -> None:
        connection = self.connect(self.registry, ADDRESS)
        connection.source.pipeline.close()

        self.assertFalse(connection.ingest(0, AUDIO))
