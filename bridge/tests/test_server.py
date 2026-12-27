import socket
from contextlib import asynccontextmanager
from typing import TYPE_CHECKING, cast
from unittest.mock import MagicMock, patch

import pytest
from fastapi.testclient import TestClient

import streamline_bridge.server as bridge_server
from streamline_bridge.discovery import SERVICE_TYPE
from streamline_bridge.settings import Settings

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Callable
    from pathlib import Path

    import uvicorn
    from fastapi import FastAPI
    from zeroconf import ServiceInfo


@pytest.fixture
def make_settings(tmp_path: Path) -> Callable[..., Settings]:
    return lambda **settings: Settings.model_validate({"data_dir": tmp_path, **settings})


def serve(server: uvicorn.Server) -> None:
    """Start and stop what runs beside the HTTP server, without a socket."""
    with TestClient(cast("FastAPI", server.config.app)):
        pass


@pytest.mark.parametrize("bind", ["127.0.0.1", "::1"], ids=["occupied port", "other address family"])
def test_required_pcm_bind_failure_exits_before_http_serving(bind: str, make_settings: Callable[..., Settings]) -> None:
    with (
        socket.create_server(("127.0.0.1", 0)) as blocker,
        patch.object(bridge_server, "serve") as serve,
    ):
        port: int = blocker.getsockname()[1]
        assert bridge_server.run(make_settings(tcp_bind=bind, tcp_port=port)) == 1

    serve.assert_not_called()


def test_recordings_finalize_before_sendspin_publishers_disconnect(make_settings: Callable[..., Settings]) -> None:
    calls: list[str] = []
    recordings = MagicMock()
    recordings.shutdown.side_effect = lambda: calls.append("recordings")

    @asynccontextmanager
    async def publishing() -> AsyncIterator[None]:
        yield
        calls.append("sendspin")

    sendspin = MagicMock(publishing=publishing)
    settings = make_settings(api_token="a" * 16, sendspin_server_url="ws://192.0.2.30:8927/sendspin")

    with (
        patch.object(bridge_server, "TcpIngestServer"),
        patch.object(bridge_server, "RecordingStore"),
        patch.object(bridge_server, "RecordingService", return_value=recordings),
        patch.object(bridge_server, "SendspinService", return_value=sendspin),
        patch.object(bridge_server, "serve", serve),
    ):
        assert bridge_server.run(settings) == 0

    assert calls == ["recordings", "sendspin"]


def test_the_listener_is_advertised_only_while_it_accepts_connections(make_settings: Callable[..., Settings]) -> None:
    calls: list[str] = []
    pcm = MagicMock()
    pcm.start.side_effect = lambda: calls.append("listen")
    pcm.close.side_effect = lambda: calls.append("close listener")

    @asynccontextmanager
    async def advertised(info: ServiceInfo) -> AsyncIterator[None]:
        calls.append(f"advertise {info.name} {info.parsed_addresses()} {info.port} {info.decoded_properties}")
        yield
        calls.append("withdraw")

    with (
        patch.object(bridge_server, "TcpIngestServer", return_value=pcm),
        patch.object(bridge_server, "advertised", advertised),
        patch.object(bridge_server, "serve", serve),
    ):
        settings = make_settings(bridge_name="Den", tcp_bind="192.0.2.20", tcp_port=39001, http_port=8089)
        assert bridge_server.run(settings) == 0

    assert calls == [
        "listen",
        f"advertise Den.{SERVICE_TYPE} ['192.0.2.20'] 39001 {{'txtvers': '1', 'http_port': '8089'}}",
        "withdraw",
        "close listener",
    ]
