"""Recordings: their control, their list and their download."""

from typing import TYPE_CHECKING, Annotated

from fastapi import APIRouter, Depends, Security
from fastapi.responses import StreamingResponse
from fastapi.security import APIKeyQuery

from streamline_bridge.api_models import (
    DeleteRecordingResult,
    DownloadTicket,
    RecordingCapabilities,
    RecordingId,
    RecordingList,
    RecordingResult,
    StartRecordingRequest,
)
from streamline_bridge.http.auth import holds_token, require_token, unauthorized
from streamline_bridge.http.download_tickets import TICKET_SECONDS
from streamline_bridge.http.errors import BODY_TOO_LARGE, error_responses
from streamline_bridge.http.services import ServicesDep

if TYPE_CHECKING:
    from collections.abc import Iterator

router = APIRouter()
control = APIRouter(dependencies=[Depends(require_token)], responses=error_responses(401, 503))

Ticket = Annotated[str | None, Security(APIKeyQuery(name="ticket", auto_error=False, scheme_name="recording_ticket"))]


@router.get("/api/recordings/capabilities", summary="Read recording availability and limits")
def get_recording_capabilities(services: ServicesDep) -> RecordingCapabilities:
    return services.recordings.capabilities()


@router.get(
    "/api/recordings/{recording_id}/file",
    summary="Download a recording with bearer authentication or a one-use ticket",
    response_class=StreamingResponse,
    responses={200: {"content": {"audio/wav": {}}}, **error_responses(401, 404, 503)},
)
def download_recording(
    recording_id: RecordingId,
    services: ServicesDep,
    authorized: Annotated[bool, Depends(holds_token)],
    ticket: Ticket,
) -> StreamingResponse:
    if not authorized and not (ticket and services.download_tickets.redeem(ticket, recording_id)):
        raise unauthorized("Use the bridge API token or request a new download ticket.")
    opened = services.recordings.open_file(recording_id)

    def body() -> Iterator[bytes]:
        with opened.source:
            while chunk := opened.source.read(64 * 1024):
                yield chunk

    return StreamingResponse(
        body(),
        media_type="audio/wav",
        headers={
            "Content-Length": str(opened.size),
            "Content-Disposition": f'attachment; filename="{opened.name}"',
            "Cache-Control": "private, no-store",
        },
    )


@control.get("/api/recordings", summary="List active and saved recordings")
def list_recordings(services: ServicesDep) -> RecordingList:
    return services.recordings.list()


@control.post(
    "/api/recordings",
    status_code=201,
    summary="Start a recording",
    responses=error_responses(404, 409, 507) | BODY_TOO_LARGE,
)
def start_recording(body: StartRecordingRequest, services: ServicesDep) -> RecordingResult:
    return RecordingResult(recording=services.recordings.start(body.source, body.title))


@control.post(
    "/api/recordings/{recording_id}/stop", summary="Stop and finalize a recording", responses=error_responses(409)
)
def stop_recording(recording_id: RecordingId, services: ServicesDep) -> RecordingResult:
    return RecordingResult(recording=services.recordings.stop(recording_id))


@control.post(
    "/api/recordings/{recording_id}/download-ticket",
    status_code=201,
    summary="Create a one-use download ticket",
    responses=error_responses(404),
)
def create_recording_download_ticket(recording_id: RecordingId, services: ServicesDep) -> DownloadTicket:
    services.recordings.ensure_file(recording_id)
    ticket = services.download_tickets.issue(recording_id)
    return DownloadTicket(url=f"/api/recordings/{recording_id}/file?ticket={ticket}", expires_in_seconds=TICKET_SECONDS)


@control.delete(
    "/api/recordings/{recording_id}", summary="Delete a saved recording", responses=error_responses(404, 409)
)
def delete_recording(recording_id: RecordingId, services: ServicesDep) -> DeleteRecordingResult:
    services.recordings.delete(recording_id)
    return DeleteRecordingResult(deleted=recording_id)


router.include_router(control)
