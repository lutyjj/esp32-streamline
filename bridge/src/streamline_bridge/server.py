"""Bridge process wiring."""

from __future__ import annotations

import logging
from importlib.metadata import PackageNotFoundError, version

import uvicorn
from pydantic import ValidationError

from streamline_bridge.discovery import BridgeAdvertisement, advertise
from streamline_bridge.http import make_app
from streamline_bridge.http_ingress import ProgressDeadlineH11Protocol
from streamline_bridge.pipeline import AudioPipeline
from streamline_bridge.recording import RecordingService, RecordingStore
from streamline_bridge.sendspin import SendspinIdentityStore, SendspinService
from streamline_bridge.settings import Settings
from streamline_bridge.sources import SourceRegistry
from streamline_bridge.tcp import TcpIngestServer
from streamline_bridge.transport import TransportControl, TransportStateStore

logger = logging.getLogger(__name__)
HTTP_GRACEFUL_SHUTDOWN_SECONDS = 5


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
    pcm_server = TcpIngestServer(
        sources,
        settings.tcp_bind,
        settings.tcp_port,
        settings.source_idle_timeout_seconds,
        max_connections=settings.max_sources * 2,
        authenticators=transport,
    )
    transport.bind_producer_disconnect(pcm_server.close_producers)
    server = uvicorn.Server(
        uvicorn.Config(
            make_app(
                sources,
                bridge_version(),
                recordings,
                transport,
                api_token=settings.api_token.get_secret_value() if settings.api_token else None,
                healthy=lambda: pcm_server.healthy,
                progress_deadline_seconds=settings.http_request_timeout_seconds,
                public_url=str(settings.public_url or "").rstrip("/"),
                sendspin=sendspin,
            ),
            host=settings.http_bind,
            port=settings.http_port,
            log_config=None,
            # Uvicorn counts the current connection before applying its >= limit.
            limit_concurrency=settings.max_http_connections + 1,
            # One knob, applied as a progress deadline at every phase: header
            # reads and body reads through the protocol, response writes
            # through the ingress guard, and keep-alive idling by uvicorn.
            timeout_keep_alive=settings.http_request_timeout_seconds,
            timeout_graceful_shutdown=HTTP_GRACEFUL_SHUTDOWN_SECONDS,
            http=ProgressDeadlineH11Protocol,
        )
    )
    result = 0
    advertisement: BridgeAdvertisement | None = None
    try:
        pcm_server.start(on_failure=lambda _exc: setattr(server, "should_exit", True))
        advertisement = advertise(
            settings.bridge_name, settings.tcp_bind, settings.tcp_port, settings.http_bind, settings.http_port
        )
        if sendspin is not None:
            sendspin.start()
            logger.info("publishing sources to Sendspin server %s", settings.sendspin_server_url)
        logger.info("serving HTTP WAV on http://%s:%s/streamline.wav", settings.http_bind, settings.http_port)
        server.run()
        if pcm_server.failure is not None:
            result = 1
    except OSError as exc:
        logger.error("cannot start PCM listener on %s:%s: %s", settings.tcp_bind, settings.tcp_port, exc)
        result = 1
    except KeyboardInterrupt:
        logger.info("stopped")
    finally:
        if advertisement is not None:
            advertisement.close()
        pcm_server.close()
        recordings.shutdown()
        if sendspin is not None:
            sendspin.close()
        sources.close()
    return result


if __name__ == "__main__":
    raise SystemExit(main())
