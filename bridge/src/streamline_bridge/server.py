"""Bridge process wiring."""

import logging
from contextlib import AsyncExitStack, asynccontextmanager
from importlib.metadata import PackageNotFoundError, version
from typing import TYPE_CHECKING

from pydantic import ValidationError

from streamline_bridge.discovery import advertised, bridge_service
from streamline_bridge.http import Services, make_app, make_server, serve
from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.sendspin import SendspinIdentityStore, SendspinService
from streamline_bridge.settings import Settings
from streamline_bridge.sources import SourceRegistry
from streamline_bridge.tcp import TcpIngestServer
from streamline_bridge.transport import TransportControl, TransportStateStore

if TYPE_CHECKING:
    from collections.abc import AsyncIterator

    from fastapi import FastAPI

logger = logging.getLogger(__name__)


def bridge_version() -> str:
    try:
        return version("streamline-bridge")
    except PackageNotFoundError:
        return "dev"


def main() -> int:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    try:
        settings = Settings()
    except ValidationError as exc:
        raise SystemExit(str(exc)) from None
    return run(settings)


def run(settings: Settings) -> int:
    def make_pipeline() -> AudioPipeline:
        return AudioPipeline(
            max_client_chunks=settings.client_buffer_chunks,
            playout_buffer_seconds=settings.playout_buffer_seconds,
            max_playout_buffer_seconds=settings.max_playout_buffer_seconds,
            max_repeat_conceal_packets=settings.max_repeat_conceal_packets,
            max_outage_silence_seconds=settings.max_outage_silence_seconds,
        )

    sources = SourceRegistry(
        make_pipeline,
        max_sources=settings.max_sources,
        allowed=frozenset(map(str, settings.source_allow)),
        eviction_idle_seconds=settings.source_eviction_idle_seconds,
    )
    recordings = RecordingService(sources, RecordingStore(settings.data_dir / "recordings"))
    sendspin: SendspinService | None = None
    if settings.sendspin_server_url is not None:
        sendspin = SendspinService(
            sources,
            str(settings.sendspin_server_url),
            SendspinIdentityStore(settings.data_dir / "sendspin"),
            bridge_version(),
        )
    transport = TransportControl(
        TransportStateStore(settings.data_dir / "transport.json", maximum=settings.max_sources * 2),
        port=settings.tcp_port,
    )
    try:
        pcm_server = TcpIngestServer(
            sources,
            settings.tcp_bind,
            settings.tcp_port,
            settings.source_idle_timeout_seconds,
            max_connections=settings.max_sources * 2,
            authenticator=transport.current_authenticator,
        )
    except OSError as exc:
        logger.error("cannot start PCM listener on %s:%s: %s", settings.tcp_bind, settings.tcp_port, exc)
        return 1
    transport.bind_drop_connections(pcm_server.drop_connections)
    service = bridge_service(
        settings.bridge_name, settings.tcp_bind, settings.tcp_port, settings.http_bind, settings.http_port
    )

    @asynccontextmanager
    async def lifespan(_app: FastAPI) -> AsyncIterator[None]:
        """Run the rest of the bridge while the HTTP server runs.

        A signal ends the process once the HTTP server has stopped, so all that must end
        in order ends here.
        """
        async with AsyncExitStack() as running:
            running.callback(sources.close)
            if sendspin is not None:
                running.callback(sendspin.close)
                sendspin.start()
                logger.info("publishing sources to Sendspin server %s", settings.sendspin_server_url)
            running.callback(recordings.shutdown)
            running.callback(pcm_server.close)
            pcm_server.start()
            await running.enter_async_context(advertised(service))
            logger.info("serving HTTP WAV on http://%s:%s/streamline.wav", settings.http_bind, settings.http_port)
            yield

    app = make_app(
        Services(
            version=bridge_version(),
            sources=sources,
            recordings=recordings,
            transport=transport,
            sendspin=sendspin,
            api_token=settings.api_token.get_secret_value() if settings.api_token else None,
            public_url=str(settings.public_url or "").rstrip("/"),
            healthy=lambda: pcm_server.healthy,
        ),
        lifespan,
    )
    server = make_server(app, settings.http_bind, settings.http_port, max_connections=settings.max_http_connections)
    serve(server)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
