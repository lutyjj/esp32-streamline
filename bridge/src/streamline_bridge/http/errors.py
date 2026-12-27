"""One shape for every error of the API."""

from typing import TYPE_CHECKING, Any

from fastapi import HTTPException
from fastapi.responses import JSONResponse, PlainTextResponse

from streamline_bridge.api_models import ErrorDetail, ErrorResponse

if TYPE_CHECKING:
    from collections.abc import Mapping

    from fastapi import Request
    from fastapi.exceptions import RequestValidationError
    from starlette.exceptions import HTTPException as StarletteHTTPException

    from streamline_bridge.recording import RecordingError
    from streamline_bridge.sources import SourceSelectionError

RECORDING_ERROR_STATUS = {
    "invalid-source": 400,
    "not-found": 404,
    "not-active": 409,
    "source-busy": 409,
    "recording-active": 409,
    "storage-full": 507,
    "storage-unavailable": 507,
}

MAX_BODY_BYTES = 4096
BODY_TOO_LARGE: dict[int | str, dict[str, Any]] = {
    413: {"description": f"The request body is larger than {MAX_BODY_BYTES} bytes", "content": {"text/plain": {}}}
}


def error_responses(*statuses: int) -> dict[int | str, dict[str, Any]]:
    return {status: {"model": ErrorResponse} for status in statuses}


def api_error(status: int, code: str, message: str, headers: Mapping[str, str] | None = None) -> HTTPException:
    return HTTPException(status, {"code": code, "message": message}, headers)


async def http_error(_request: Request, exc: StarletteHTTPException) -> JSONResponse:
    raw_detail: object = exc.detail
    detail = raw_detail if isinstance(raw_detail, dict) else {"code": "http-error", "message": str(raw_detail)}
    return _response(exc.status_code, ErrorDetail(**detail), exc.headers)


async def body_too_large(_request: Request, exc: StarletteHTTPException) -> PlainTextResponse:
    # The middleware itself answers a body whose declared length is too large, in plain text.
    return PlainTextResponse(exc.detail, exc.status_code)


async def invalid_request(_request: Request, exc: RequestValidationError) -> JSONResponse:
    first = exc.errors()[0]
    location = first["loc"]
    # ("body", "title") or ("path", "key_id") names a field; a malformed body names none.
    field = str(location[1]) if len(location) == 2 and location[0] in ("body", "path") else None
    return _response(400, ErrorDetail(code="invalid-request", message=first["msg"], field=field))


async def recording_error(_request: Request, exc: RecordingError) -> JSONResponse:
    field = "source" if exc.code == "invalid-source" else None
    return _response(
        RECORDING_ERROR_STATUS.get(exc.code, 500), ErrorDetail(code=exc.code, message=exc.message, field=field)
    )


async def source_error(_request: Request, exc: SourceSelectionError) -> JSONResponse:
    return _response(exc.status, ErrorDetail(code="invalid-source", message=exc.message))


def _response(status: int, error: ErrorDetail, headers: Mapping[str, str] | None = None) -> JSONResponse:
    return JSONResponse(ErrorResponse(error=error).model_dump(), status, headers)
