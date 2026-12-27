import socket
from typing import TYPE_CHECKING
from unittest.mock import MagicMock, patch

import pytest

import streamline_bridge.server as bridge_server
from streamline_bridge.settings import Settings

if TYPE_CHECKING:
    from collections.abc import Callable
    from pathlib import Path


@pytest.fixture
def make_settings(tmp_path: Path) -> Callable[..., Settings]:
    return lambda **settings: Settings.model_validate({"data_dir": tmp_path, **settings})


@pytest.mark.parametrize("bind", ["127.0.0.1", "::1"], ids=["occupied port", "other address family"])
def test_required_pcm_bind_failure_exits_before_http_serving(bind: str, make_settings: Callable[..., Settings]) -> None:
    with (
        socket.create_server(("127.0.0.1", 0)) as blocker,
        patch.object(bridge_server, "advertise") as advertise,
        patch.object(bridge_server, "serve") as serve,
    ):
        port: int = blocker.getsockname()[1]
        assert bridge_server.run(make_settings(tcp_bind=bind, tcp_port=port)) == 1

    advertise.assert_not_called()
    serve.assert_not_called()


def test_recordings_finalize_before_sendspin_publishers_disconnect(make_settings: Callable[..., Settings]) -> None:
    calls: list[str] = []
    recordings = MagicMock()
    recordings.shutdown.side_effect = lambda: calls.append("recordings")
    sendspin = MagicMock()
    sendspin.close.side_effect = lambda: calls.append("sendspin")
    settings = make_settings(api_token="a" * 16, sendspin_server_url="ws://192.0.2.30:8927/sendspin")

    with (
        patch.object(bridge_server, "TcpIngestServer"),
        patch.object(bridge_server, "RecordingStore"),
        patch.object(bridge_server, "RecordingService", return_value=recordings),
        patch.object(bridge_server, "SendspinService", return_value=sendspin),
        patch.object(bridge_server, "advertise", return_value=None),
        patch.object(bridge_server, "serve"),
    ):
        assert bridge_server.run(settings) == 0

    assert calls == ["recordings", "sendspin"]


def test_the_listener_is_advertised_only_while_it_accepts_connections(make_settings: Callable[..., Settings]) -> None:
    calls: list[str] = []
    pcm = MagicMock()
    pcm.start.side_effect = lambda: calls.append("listen")
    pcm.close.side_effect = lambda: calls.append("close listener")
    advertisement = MagicMock()
    advertisement.close.side_effect = lambda: calls.append("withdraw")

    def advertise(name: str, tcp_bind: str, tcp_port: int, http_bind: str, http_port: int) -> MagicMock:
        calls.append(f"advertise {name} {tcp_bind}:{tcp_port} {http_bind}:{http_port}")
        return advertisement

    with (
        patch.object(bridge_server, "TcpIngestServer", return_value=pcm),
        patch.object(bridge_server, "advertise", side_effect=advertise),
        patch.object(bridge_server, "serve", side_effect=lambda _server: calls.append("serve")),
    ):
        assert bridge_server.run(make_settings(bridge_name="Den", tcp_port=39001, http_port=8089)) == 0

    assert calls == ["listen", "advertise Den 0.0.0.0:39001 0.0.0.0:8089", "serve", "withdraw", "close listener"]
