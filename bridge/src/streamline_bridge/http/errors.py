"""One shape for every error of the API."""

from typing import TYPE_CHECKING, Any

from fastapi.responses import JSONResponse, PlainTextResponse

from streamline_bridge.api_models import ErrorResponse

if TYPE_CHECKING:
    from collections.abc import Mapping

    from fastapi import Request
    from fastapi.exceptions import RequestValidationError
    from starlette.exceptions import HTTPException as StarletteHTTPException

    from streamline_bridge.refusal import RefusedError

MAX_BODY_BYTES = 4096
BODY_TOO_LARGE: dict[int | str, dict[str, Any]] = {
    413: {"description": f"The request body is larger than {MAX_BODY_BYTES} bytes", "content": {"text/plain": {}}}
}


def error_responses(*statuses: int) -> dict[int | str, dict[str, Any]]:
    return {status: {"model": ErrorResponse} for status in statuses}


async def http_error(_request: Request, exc: StarletteHTTPException) -> JSONResponse:
    return _response(exc.status_code, exc.detail, headers=exc.headers)


async def body_too_large(_request: Request, exc: StarletteHTTPException) -> PlainTextResponse:
    # The middleware itself answers a body whose declared length is too large, in plain text.
    return PlainTextResponse(exc.detail, exc.status_code)


async def invalid_request(_request: Request, exc: RequestValidationError) -> JSONResponse:
    first = exc.errors()[0]
    location = first["loc"]
    # ("body", "title") or ("query", "source") names a field; ("body", 12) is a place in malformed JSON.
    field = location[1] if len(location) == 2 and isinstance(location[1], str) else None
    return _response(400, first["msg"], field)


async def refused(_request: Request, exc: RefusedError) -> JSONResponse:
    return _response(exc.status, str(exc), exc.field)


def _response(
    status: int, error: str, field: str | None = None, headers: Mapping[str, str] | None = None
) -> JSONResponse:
    return JSONResponse(ErrorResponse(error=error, field=field).model_dump(), status, headers)
