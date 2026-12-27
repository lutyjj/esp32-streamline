import socket
import unittest
from tempfile import TemporaryDirectory
from typing import Any
from unittest.mock import MagicMock, patch

import streamline_bridge.server as bridge_server
from streamline_bridge.settings import Settings


class ServerTestCase(unittest.TestCase):
    def settings(self, **settings: Any) -> Settings:
        return Settings.model_validate({"data_dir": self.enterContext(TemporaryDirectory()), **settings})


class BridgeServerTests(ServerTestCase):
    def test_required_pcm_bind_failure_exits_before_http_serving(self) -> None:
        blocker = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        blocker.bind(("127.0.0.1", 0))
        blocker.listen()
        cases = (
            ("127.0.0.1", blocker.getsockname()[1]),
            ("::1", 0),
        )
        try:
            for bind, port in cases:
                with self.subTest(bind=bind, port=port):
                    with (
                        patch.object(bridge_server, "advertise") as advertise,
                        patch.object(bridge_server, "serve") as serve,
                    ):
                        result = bridge_server.run(self.settings(tcp_bind=bind, tcp_port=port or 39000))

                    self.assertEqual(result, 1)
                    advertise.assert_not_called()
                    serve.assert_not_called()
        finally:
            blocker.close()


class ShutdownOrderTests(ServerTestCase):
    def test_recordings_finalize_before_sendspin_publishers_disconnect(self) -> None:
        calls: list[str] = []
        recordings = MagicMock()
        recordings.shutdown.side_effect = lambda: calls.append("recordings")
        sendspin = MagicMock()
        sendspin.close.side_effect = lambda: calls.append("sendspin")
        settings = self.settings(api_token="a" * 16, sendspin_server_url="ws://192.0.2.30:8927/sendspin")

        with (
            patch.object(bridge_server, "TcpIngestServer"),
            patch.object(bridge_server, "RecordingStore"),
            patch.object(bridge_server, "RecordingService", return_value=recordings),
            patch.object(bridge_server, "SendspinService", return_value=sendspin),
            patch.object(bridge_server, "advertise", return_value=None),
            patch.object(bridge_server, "serve"),
        ):
            self.assertEqual(
                bridge_server.run(settings),
                0,
            )

        self.assertEqual(calls, ["recordings", "sendspin"])

    def test_the_listener_is_advertised_only_while_it_accepts_connections(self) -> None:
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
            self.assertEqual(bridge_server.run(self.settings(bridge_name="Den", tcp_port=39001, http_port=8089)), 0)

        self.assertEqual(
            calls, ["listen", "advertise Den 0.0.0.0:39001 0.0.0.0:8089", "serve", "withdraw", "close listener"]
        )
