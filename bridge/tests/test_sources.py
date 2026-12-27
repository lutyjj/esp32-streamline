import socket
import threading
import unittest
from http import HTTPStatus
from typing import TYPE_CHECKING

from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.sources import Source, SourceAdmissionError, SourceRegistry, SourceSelectionError

if TYPE_CHECKING:
    from streamline_bridge.api_models import TransportMode


class FakeTime:
    def __init__(self) -> None:
        self.value = 0.0

    def __call__(self) -> float:
        return self.value

    def advance(self, seconds: float) -> None:
        self.value += seconds


def make_pipeline() -> AudioPipeline:
    return AudioPipeline(4, 0.001, 1, 1.0, start_worker=False)


class SourceRegistryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.time = FakeTime()

    def registry(self, max_sources: int = 2, allowed: frozenset[str] = frozenset()) -> SourceRegistry[AudioPipeline]:
        return SourceRegistry(make_pipeline, max_sources, allowed, eviction_idle_seconds=10.0, now=self.time)

    def disconnect(
        self,
        registry: SourceRegistry[AudioPipeline],
        key: str,
        *,
        peer_ip: str | None = None,
        transport: TransportMode = "cleartext",
    ) -> Source[AudioPipeline]:
        server, peer = socket.socketpair()
        try:
            lease = registry.lease_producer(key, server, peer_ip=peer_ip, transport=transport)
            lease.close()
            return lease.source
        finally:
            peer.close()
            server.close()

    def test_bare_stream_lease_is_adopted_atomically_by_the_first_producer(self) -> None:
        registry = self.registry()
        http = registry.lease_http(None)
        server, peer = socket.socketpair()
        try:
            producer = registry.lease_producer("192.0.2.10", server)

            self.assertIs(producer.hub, http.hub)
            self.assertEqual(registry.snapshot().keys(), {"192.0.2.10"})
        finally:
            producer.close()
            http.close()
            peer.close()
            server.close()

    def test_reconnect_before_expiry_preserves_pipeline(self) -> None:
        registry = self.registry()
        first = self.disconnect(registry, "192.0.2.10")
        self.time.advance(9.0)

        server, peer = socket.socketpair()
        try:
            lease = registry.lease_producer("192.0.2.10", server)
            self.assertIs(lease.source, first)
        finally:
            lease.close()
            peer.close()
            server.close()

    def test_disconnected_dynamic_source_is_evicted_and_admission_recovers_after_ip_churn(self) -> None:
        registry = self.registry(max_sources=2)
        self.disconnect(registry, "192.0.2.10")
        self.disconnect(registry, "192.0.2.11")
        with self.assertRaises(SourceAdmissionError):
            self.disconnect(registry, "192.0.2.12")
        self.time.advance(10.0)

        admitted = self.disconnect(registry, "192.0.2.12")

        self.assertEqual(admitted.key, "192.0.2.12")

    def test_atomic_consumer_lease_prevents_eviction_after_selection(self) -> None:
        registry = self.registry()
        source = self.disconnect(registry, "192.0.2.10")
        self.time.advance(9.0)

        lease = registry.lease_http("192.0.2.10")
        self.time.advance(20.0)

        self.assertIs(lease.source, source)
        self.assertIn("192.0.2.10", registry.snapshot())
        lease.close()

    def test_active_producer_http_client_recording_and_sendspin_stream_prevent_eviction(self) -> None:
        registry = self.registry()
        server, peer = socket.socketpair()
        producer = registry.lease_producer("192.0.2.10", server)
        try:
            self.time.advance(20.0)
            self.assertIn("192.0.2.10", registry.snapshot())
            producer.close()

            http = registry.lease_http("192.0.2.10")
            self.time.advance(20.0)
            self.assertIn("192.0.2.10", registry.snapshot())
            http.close()

            recording = registry.lease_recording("192.0.2.10")
            self.time.advance(20.0)
            self.assertIn("192.0.2.10", registry.snapshot())
            recording.close()

            sendspin = registry.lease_sendspin("192.0.2.10")
            self.time.advance(20.0)
            self.assertEqual(registry.snapshot()["192.0.2.10"].lifecycle.sendspin_streams, 1)
            sendspin.close()
            self.assertEqual(registry.snapshot()["192.0.2.10"].lifecycle.sendspin_streams, 0)
            self.time.advance(20.0)
            self.assertNotIn("192.0.2.10", registry.snapshot())
        finally:
            producer.close()
            peer.close()
            server.close()

    def test_allowlisted_source_remains_addressable_before_connection(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        self.time.advance(100.0)
        lifecycle = registry.snapshot()["192.0.2.10"].lifecycle
        self.assertEqual(lifecycle.state, "allowlisted")
        self.assertEqual(lifecycle.admission, "allowlisted")
        self.assertFalse(lifecycle.dynamic)

        lease = registry.lease_http("192.0.2.10")

        self.assertEqual(lease.key, "192.0.2.10")
        lease.close()

    def test_identified_snapshot_omits_placeholder_slots(self) -> None:
        unlisted = self.registry()
        with unlisted.lease_http(None):
            self.assertEqual(unlisted.identified_snapshot(), {})
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        key_id = "eli1-00112233445566778899aabbccddeeff"
        with registry.lease_http(None):
            self.assertEqual(registry.identified_snapshot(), {})

        self.disconnect(registry, key_id, peer_ip="192.0.2.10", transport="tls-psk")

        self.assertEqual(set(registry.identified_snapshot()), {key_id})

    def test_an_identified_address_stays_published_until_another_key_adopts_it(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        self.disconnect(registry, "192.0.2.10")
        self.time.advance(100.0)
        self.assertEqual(registry.identified_snapshot()["192.0.2.10"].lifecycle.state, "allowlisted")

        key_id = "eli1-00112233445566778899aabbccddeeff"
        self.disconnect(registry, key_id, peer_ip="192.0.2.10", transport="tls-psk")

        self.assertEqual(set(registry.identified_snapshot()), {key_id})

    def test_an_allowlisted_address_is_selectable_again_after_its_adopting_key_is_evicted(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        key_id = "eli1-00112233445566778899aabbccddeeff"
        self.disconnect(registry, key_id, peer_ip="192.0.2.10", transport="tls-psk")
        self.time.advance(10.0)

        with registry.lease_http("192.0.2.10") as lease:
            self.assertEqual(lease.key, "192.0.2.10")
        self.assertEqual(set(registry.snapshot()), {"192.0.2.10"})

    def test_an_adopted_address_comes_back_even_after_its_key_moves_to_another_address(self) -> None:
        registry = self.registry(2, frozenset({"192.0.2.10", "192.0.2.11"}))
        key_id = "eli1-00112233445566778899aabbccddeeff"
        self.disconnect(registry, key_id, peer_ip="192.0.2.10", transport="tls-psk")
        self.disconnect(registry, key_id, peer_ip="192.0.2.11", transport="tls-psk")
        self.time.advance(10.0)

        self.assertEqual(set(registry.snapshot()), {"192.0.2.10", "192.0.2.11"})
        with registry.lease_http("192.0.2.10") as lease:
            self.assertEqual(lease.key, "192.0.2.10")

    def test_a_cleartext_reconnect_does_not_take_a_source_that_owes_another_address(self) -> None:
        registry = self.registry(2, frozenset({"192.0.2.10", "192.0.2.11"}))
        first = "eli1-00112233445566778899aabbccddeeff"
        second = "eli1-ffeeddccbbaa99887766554433221100"
        self.disconnect(registry, first, peer_ip="192.0.2.10", transport="tls-psk")
        self.disconnect(registry, second, peer_ip="192.0.2.11", transport="tls-psk")
        self.disconnect(registry, first, peer_ip="192.0.2.11", transport="tls-psk")
        self.disconnect(registry, "192.0.2.11")
        self.time.advance(10.0)

        self.assertEqual(set(registry.snapshot()), {"192.0.2.10", "192.0.2.11"})

    def test_a_new_key_can_take_over_a_source_that_owes_another_address(self) -> None:
        registry = self.registry(2, frozenset({"192.0.2.10", "192.0.2.11"}))
        first = "eli1-00112233445566778899aabbccddeeff"
        third = "eli1-0123456789abcdef0123456789abcdef"
        self.disconnect(registry, first, peer_ip="192.0.2.10", transport="tls-psk")
        self.disconnect(registry, first, peer_ip="192.0.2.11", transport="tls-psk")
        with registry.lease_http("192.0.2.11"):
            admitted = self.disconnect(registry, third, peer_ip="192.0.2.11", transport="tls-psk")
            self.assertEqual(admitted.key, third)
        self.time.advance(10.0)

        self.assertEqual(set(registry.snapshot()), {"192.0.2.10", "192.0.2.11"})

    def test_status_exposes_pending_and_disconnected_lifecycle_states(self) -> None:
        registry = self.registry()
        pending = registry.lease_http(None)
        self.assertEqual(registry.snapshot()["pending"].lifecycle.state, "pending")
        pending.close()

        source = self.disconnect(registry, "192.0.2.10")

        self.assertEqual(registry.snapshot()[source.key].lifecycle.state, "disconnected")

    def test_source_selection_errors_remain_compatible(self) -> None:
        registry = self.registry()
        with self.assertRaises(SourceSelectionError) as malformed:
            registry.lease_http("bridge.local")
        with self.assertRaises(SourceSelectionError) as missing:
            registry.lease_http("192.0.2.10")
        self.assertEqual(malformed.exception.status, HTTPStatus.BAD_REQUEST)
        self.assertEqual(missing.exception.status, HTTPStatus.NOT_FOUND)

    def test_authenticated_identity_is_dynamic_while_peer_admission_is_allowlisted(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        key_id = "eli1-00112233445566778899aabbccddeeff"
        server, peer = socket.socketpair()
        try:
            lease = registry.lease_producer(key_id, server, peer_ip="192.0.2.10", transport="tls-psk")

            lifecycle = registry.snapshot()[key_id].lifecycle
            self.assertEqual(lifecycle.peer_ip, "192.0.2.10")
            self.assertEqual(lifecycle.transport, "tls-psk")
            self.assertEqual(lifecycle.admission, "allowlisted")
            self.assertTrue(lifecycle.dynamic)
        finally:
            lease.close()
            peer.close()
            server.close()

    def test_one_slot_key_rotation_reuses_an_eligible_disconnected_identity(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        first_id = "eli1-00112233445566778899aabbccddeeff"
        second_id = "eli1-ffeeddccbbaa99887766554433221100"
        first_server, first_peer = socket.socketpair()
        second_server, second_peer = socket.socketpair()
        try:
            first = registry.lease_producer(first_id, first_server, peer_ip="192.0.2.10", transport="tls-psk")
            first.close()

            second = registry.lease_producer(second_id, second_server, peer_ip="192.0.2.10", transport="tls-psk")

            self.assertIs(second.hub, first.hub)
            self.assertEqual(registry.snapshot().keys(), {second_id})
        finally:
            first.close()
            second.close()
            first_peer.close()
            first_server.close()
            second_peer.close()
            second_server.close()

    def test_distinct_tls_identities_from_one_peer_use_available_slots(self) -> None:
        registry = self.registry(2, frozenset({"192.0.2.10"}))
        first_id = "eli1-00112233445566778899aabbccddeeff"
        second_id = "eli1-ffeeddccbbaa99887766554433221100"
        first = self.disconnect(registry, first_id, peer_ip="192.0.2.10", transport="tls-psk")

        second = self.disconnect(registry, second_id, peer_ip="192.0.2.10", transport="tls-psk")

        self.assertIsNot(first, second)
        self.assertEqual(registry.snapshot().keys(), {first_id, second_id})

    def test_active_identity_claims_block_one_slot_key_rotation(self) -> None:
        first_id = "eli1-00112233445566778899aabbccddeeff"
        second_id = "eli1-ffeeddccbbaa99887766554433221100"
        for kind in ("producer", "http", "recording", "sendspin"):
            with self.subTest(kind=kind):
                registry = self.registry(1, frozenset({"192.0.2.10"}))
                source = self.disconnect(registry, first_id, peer_ip="192.0.2.10", transport="tls-psk")
                server, peer = socket.socketpair()
                replacement, replacement_peer = socket.socketpair()
                if kind == "producer":
                    claim = registry.lease_producer(first_id, server, peer_ip="192.0.2.10", transport="tls-psk")
                elif kind == "http":
                    claim = registry.lease_http(first_id)
                elif kind == "recording":
                    claim = registry.lease_recording(first_id)
                else:
                    claim = registry.lease_sendspin(first_id)
                try:
                    with self.assertRaises(SourceAdmissionError):
                        registry.lease_producer(
                            second_id,
                            replacement,
                            peer_ip="192.0.2.10",
                            transport="tls-psk",
                        )
                    self.assertIs(claim.source, source)
                finally:
                    claim.close()
                    server.close()
                    peer.close()
                    replacement.close()
                    replacement_peer.close()

    def test_active_allowlisted_http_source_is_not_rekeyed_at_capacity(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        http = registry.lease_http("192.0.2.10")
        server, peer = socket.socketpair()
        try:
            with self.assertRaises(SourceAdmissionError):
                registry.lease_producer(
                    "eli1-00112233445566778899aabbccddeeff",
                    server,
                    peer_ip="192.0.2.10",
                    transport="tls-psk",
                )

            self.assertEqual(http.key, "192.0.2.10")
            self.assertEqual(registry.snapshot().keys(), {"192.0.2.10"})
        finally:
            http.close()
            server.close()
            peer.close()

    def test_bare_listener_receives_tls_source_after_allowlisted_startup(self) -> None:
        for capacity in (1, 2):
            with self.subTest(capacity=capacity):
                registry = self.registry(capacity, frozenset({"192.0.2.10"}))
                self.addCleanup(registry.close)
                server, peer = socket.socketpair()
                with registry.lease_http(None) as listener, server, peer:
                    key_id = "eli1-00112233445566778899aabbccddeeff"
                    with registry.lease_producer(key_id, server, peer_ip="192.0.2.10", transport="tls-psk") as producer:
                        self.assertIs(listener.hub, producer.hub)
                        self.assertTrue(producer.ingest(0, bytes(1024)))
                        self.assertEqual(listener.hub.snapshot().packets, 1)
                        self.assertEqual(set(registry.snapshot()), {key_id})

    def test_active_allowlisted_http_source_gets_a_distinct_tls_slot_when_available(self) -> None:
        registry = self.registry(2, frozenset({"192.0.2.10"}))
        key_id = "eli1-00112233445566778899aabbccddeeff"
        http = registry.lease_http("192.0.2.10")
        server, peer = socket.socketpair()
        producer = registry.lease_producer(key_id, server, peer_ip="192.0.2.10", transport="tls-psk")
        try:
            self.assertIsNot(http.hub, producer.hub)
            self.assertEqual(http.key, "192.0.2.10")
            self.assertEqual(registry.snapshot().keys(), {"192.0.2.10", key_id})
        finally:
            producer.close()
            http.close()
            server.close()
            peer.close()

    def test_explicit_listener_pins_identity_until_its_lease_closes(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        self.addCleanup(registry.close)
        server, peer = socket.socketpair()
        key_id = "eli1-00112233445566778899aabbccddeeff"
        with registry.lease_http(None) as bare, registry.lease_http("192.0.2.10") as explicit, server, peer:
            with self.assertRaises(SourceAdmissionError):
                registry.lease_producer(key_id, server, peer_ip="192.0.2.10", transport="tls-psk")
            explicit.close()
            explicit.close()
            with registry.lease_producer(key_id, server, peer_ip="192.0.2.10", transport="tls-psk") as producer:
                self.assertIs(bare.hub, producer.hub)
                self.assertEqual(producer.source.http_clients, 1)

    def test_allowlist_rejects_an_unlisted_peer_independently_of_identity(self) -> None:
        registry = self.registry(1, frozenset({"192.0.2.10"}))
        server, peer = socket.socketpair()
        try:
            with self.assertRaises(SourceAdmissionError):
                registry.lease_producer(
                    "eli1-ffeeddccbbaa99887766554433221100",
                    server,
                    peer_ip="192.0.2.11",
                    transport="tls-psk",
                )
        finally:
            server.close()
            peer.close()


def live_playout_workers() -> int:
    return sum(1 for thread in threading.enumerate() if thread.name == "playout-worker" and thread.is_alive())


class SourceLifecycleTests(unittest.TestCase):
    """Eviction and shutdown close pipelines instead of leaking their workers."""

    def setUp(self) -> None:
        self.time = FakeTime()
        self.registry: SourceRegistry[AudioPipeline] = SourceRegistry(
            lambda: AudioPipeline(4, 0.001, 1, 1.0),
            max_sources=2,
            eviction_idle_seconds=10.0,
            now=self.time,
        )
        self.addCleanup(self.registry.close)

    def churn_one_source(self, address: str) -> AudioPipeline:
        server, peer = socket.socketpair()
        try:
            lease = self.registry.lease_producer(address, server)
            hub = lease.hub
            lease.close()
            return hub
        finally:
            peer.close()
            server.close()

    def test_worker_count_stays_constant_under_source_churn(self) -> None:
        baseline = live_playout_workers()
        hubs = []
        for round_number in range(5):
            hubs.append(self.churn_one_source(f"192.0.2.{10 + round_number}"))
            self.time.advance(11.0)
            self.registry.snapshot()  # triggers eviction of the idle source
        for hub in hubs:
            self.assertTrue(hub.playout.closed, "eviction closes the evicted pipeline")
        self.assertEqual(live_playout_workers(), baseline, "no playout worker outlives its source")

    def test_a_refused_request_closes_the_pipeline_that_expired(self) -> None:
        hub = self.churn_one_source("192.0.2.10")
        self.time.advance(11.0)

        with self.assertRaises(SourceSelectionError):
            self.registry.lease_http("192.0.2.10")

        self.assertTrue(hub.playout.closed)

    def test_registry_close_joins_every_pipeline_worker(self) -> None:
        baseline = live_playout_workers()
        self.churn_one_source("192.0.2.10")
        self.churn_one_source("192.0.2.11")
        self.registry.close()
        self.assertEqual(live_playout_workers(), baseline)
        self.assertEqual(self.registry.snapshot(), {}, "a closed registry holds no sources")

    def test_a_closed_pipeline_disconnects_its_producer_stream(self) -> None:
        server, peer = socket.socketpair()
        try:
            lease = self.registry.lease_producer("192.0.2.10", server)
            lease.hub.close()
            self.assertFalse(lease.ingest(0, b"\x00\x00"), "ingest into a closed pipeline demands disconnect")
        finally:
            lease.close()
            peer.close()
            server.close()
