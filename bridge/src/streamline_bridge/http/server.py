"""The HTTP server of the bridge and the limits of its connections."""

import socket
from contextlib import suppress
from typing import TYPE_CHECKING

import uvicorn

if TYPE_CHECKING:
    from fastapi import FastAPI

CLIENT_TIMEOUT_SECONDS = 10
GRACEFUL_SHUTDOWN_SECONDS = 5


def make_server(app: FastAPI, host: str, port: int, max_connections: int) -> uvicorn.Server:
    return uvicorn.Server(
        uvicorn.Config(
            app,
            host=host,
            port=port,
            log_config=None,
            # Uvicorn counts the current connection before applying its >= limit.
            limit_concurrency=max_connections + 1,
            timeout_graceful_shutdown=GRACEFUL_SHUTDOWN_SECONDS,
        )
    )


def serve(server: uvicorn.Server) -> None:
    """Serve until the server stops.

    Every connection inherits the options of the listener, so the kernel closes one whose
    client takes no data or does not answer a probe. Uvicorn has no such limit of its own.
    """
    with suppress(KeyboardInterrupt), server.config.bind_socket() as listener:
        listener.setsockopt(socket.IPPROTO_TCP, socket.TCP_USER_TIMEOUT, CLIENT_TIMEOUT_SECONDS * 1000)
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
        listener.setsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPIDLE, 1)
        listener.setsockopt(socket.IPPROTO_TCP, socket.TCP_KEEPINTVL, 1)
        server.run(sockets=[listener])
