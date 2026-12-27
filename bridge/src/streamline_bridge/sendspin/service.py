"""Publish each device's bridge source to Music Assistant."""

import asyncio
import logging
from contextlib import asynccontextmanager
from http import HTTPStatus
from typing import TYPE_CHECKING

from aiosendspin.clock import RawMonotonicClock
from aiosendspin.models.types import SignalState

from streamline_bridge.api_models import SendspinPairingToken, SendspinSnapshot
from streamline_bridge.refusal import RefusedError
from streamline_bridge.sendspin.identity import SendspinStateError
from streamline_bridge.sendspin.packet_feed import PacketFeed
from streamline_bridge.sendspin.publisher import SendspinPublisher, build_client

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Set

    from aiosendspin.clock import Clock

    from streamline_bridge.api_models import SendspinSourceSnapshot, SourceSnapshot
    from streamline_bridge.sendspin.identity import SendspinIdentityStore
    from streamline_bridge.sources import SourceRegistry

logger = logging.getLogger(__name__)

RECONCILE_SECONDS = 0.5
FEED_CAPACITY_PACKETS = 188  # One second of 256-frame packets at 48 kHz.


def line_signal(source: SourceSnapshot) -> SignalState:
    """Return the line-in signal of one source: only a connected device can report one."""
    connected = source.lifecycle.state == "connected"
    return SignalState.PRESENT if connected and source.signal == "present" else SignalState.ABSENT


class SendspinService:
    """Keep one Sendspin publisher per identified registry source."""

    def __init__(
        self,
        sources: SourceRegistry,
        server_url: str,
        identities: SendspinIdentityStore,
        software_version: str,
        clock: Clock | None = None,
    ) -> None:
        self._sources = sources
        self._server_url = server_url
        self._identities = identities
        self._software_version = software_version
        self._clock = clock or RawMonotonicClock()
        self._publishers: dict[str, SendspinPublisher] = {}
        self._unpublishable: set[str] = set()
        # Each reconcile replaces the list, so another thread can read it at any time.
        self._snapshot: list[SendspinSourceSnapshot] = []

    @asynccontextmanager
    async def publishing(self) -> AsyncIterator[None]:
        """Publish the sources while the block runs."""
        logger.info("publishing sources to Sendspin server %s", self._server_url)
        reconciler = asyncio.create_task(self._reconcile_forever(), name="sendspin-reconcile")
        try:
            yield
        finally:
            reconciler.cancel()
            await asyncio.gather(reconciler, return_exceptions=True)
            await self._retire(self._publishers.keys())

    def snapshot(self) -> SendspinSnapshot:
        return SendspinSnapshot(enabled=True, server_url=self._server_url, sources=self._snapshot)

    async def create_pairing_token(self, source: str) -> SendspinPairingToken:
        publisher = self._publishers.get(source)
        if publisher is None:
            raise RefusedError(HTTPStatus.NOT_FOUND, f"source {source} is not published to Music Assistant", "source")
        token = await publisher.create_pairing_token()
        return SendspinPairingToken(source=source, client_id=publisher.client_id, token=token)

    async def _reconcile_forever(self) -> None:
        while True:
            try:
                await self._reconcile()
            except Exception:
                # One failed pass must not end publishing; the next pass retries.
                logger.exception("Sendspin reconcile pass failed")
            await asyncio.sleep(RECONCILE_SECONDS)

    async def _reconcile(self) -> None:
        wanted = {key: line_signal(source) for key, source in self._sources.identified_snapshot().items()}
        await self._retire(self._publishers.keys() - wanted.keys())
        for key in wanted.keys() - self._publishers.keys():
            publisher = await self._publish(key)
            if publisher is not None:
                self._publishers[key] = publisher
        for key, publisher in self._publishers.items():
            try:
                await publisher.report_signal(wanted[key])
            except Exception:
                logger.exception("Sendspin source %s signal report failed", key)
        self._snapshot = [publisher.snapshot() for _, publisher in sorted(self._publishers.items())]

    async def _retire(self, sources: Set[str]) -> None:
        publishers = [self._publishers.pop(source) for source in tuple(sources)]
        await asyncio.gather(*(publisher.close() for publisher in publishers), return_exceptions=True)

    async def _publish(self, source: str) -> SendspinPublisher | None:
        try:
            identity = await asyncio.to_thread(self._identities.identity, source)
            store = await self._identities.pairing_store(source)
        except (OSError, SendspinStateError) as exc:
            if source not in self._unpublishable:
                logger.error("Sendspin cannot publish source %s: %s", source, exc)
                self._unpublishable.add(source)
            return None
        self._unpublishable.discard(source)
        client = build_client(identity, f"StreamLine {source}", store, self._clock, self._software_version)
        publisher = SendspinPublisher(source, self._server_url, client, self._open_feed)
        publisher.start()
        return publisher

    def _open_feed(self, source: str) -> PacketFeed:
        try:
            lease = self._sources.lease(source, "sendspin")
        except RefusedError as exc:
            raise LookupError(str(exc)) from exc
        return PacketFeed(lease, self._clock, FEED_CAPACITY_PACKETS)
