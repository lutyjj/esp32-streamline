"""The live audio of a source as one endless WAV file."""

from typing import TYPE_CHECKING, Annotated

from fastapi import APIRouter, Depends, Query, Request
from fastapi.responses import StreamingResponse

from streamline_bridge.api_models import SourceIdentity
from streamline_bridge.fanout import ClientStream
from streamline_bridge.http.errors import error_responses
from streamline_bridge.http.services import ServicesDep
from streamline_bridge.wav import wav_header

if TYPE_CHECKING:
    from collections.abc import AsyncGenerator

router = APIRouter()


async def connect_client(
    request: Request, services: ServicesDep, source: Annotated[SourceIdentity | None, Query()] = None
) -> AsyncGenerator[ClientStream]:
    """Hold a source and a place in its client fan-out until the response ends."""
    remote = request.client.host if request.client is not None else "unknown"
    with (
        services.sources.lease(source, "http") as lease,
        lease.pipeline.clients.connect(remote, request.url.path) as stream,
    ):
        yield stream


async def wav_body(stream: ClientStream) -> AsyncGenerator[bytes]:
    yield wav_header()
    async for batch in stream.batches():
        yield batch


@router.get(
    "/streamline.wav",
    summary="Stream live PCM as WAV",
    response_class=StreamingResponse,
    responses={200: {"content": {"audio/wav": {}}}, **error_responses(404, 409)},
)
async def stream_wav(stream: Annotated[ClientStream, Depends(connect_client)]) -> StreamingResponse:
    return StreamingResponse(
        wav_body(stream), media_type="audio/wav", headers={"Cache-Control": "no-store", "Connection": "close"}
    )
