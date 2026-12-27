"""Music Assistant's side of Sendspin: aiosendspin's own server on a local port."""

import asyncio
import socket
from contextlib import asynccontextmanager
from typing import TYPE_CHECKING

from aiohttp import web
from aiohttp.test_utils import TestServer, get_port_socket
from aiosendspin.noise.keys import Identity
from aiosendspin.noise.trust_store import InMemoryServerPairingStore
from aiosendspin.server.server import SendspinServer

if TYPE_CHECKING:
    from collections.abc import AsyncIterator


class MusicAssistant:
    def __init__(self, port: int) -> None:
        self.server = SendspinServer(
            loop=asyncio.get_running_loop(),
            identity=Identity.generate(),
            server_name="music-assistant",
            pairing_store=InMemoryServerPairingStore(),
        )
        self.url = f"ws://127.0.0.1:{port}{SendspinServer.API_PATH}"
        self._port = port
        self._http: TestServer | None = None

    async def start(self) -> None:
        app = web.Application()
        app.router.add_get(SendspinServer.API_PATH, self.server.on_client_connect)
        self._http = TestServer(app, port=self._port)
        await self._http.start_server()

    async def stop(self) -> None:
        if self._http is not None:
            await self._http.close()


@asynccontextmanager
async def running_music_assistant() -> AsyncIterator[MusicAssistant]:
    # This socket never listens. It keeps the port for the server while the server is down.
    with get_port_socket("127.0.0.1", 0, socket.AF_INET) as reservation:
        assistant = MusicAssistant(reservation.getsockname()[1])
        await assistant.start()
        try:
            yield assistant
        finally:
            await assistant.stop()
            await assistant.server.close()
