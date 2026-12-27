"""The FastAPI application, whose routes and models own the OpenAPI contract."""

from typing import TYPE_CHECKING, Any

from fastapi import FastAPI
from fastapi.exceptions import RequestValidationError
from starlette.exceptions import HTTPException
from starlette.middleware.body_limit import RequestBodyLimitMiddleware

from streamline_bridge.http import errors
from streamline_bridge.http.examples import BRIDGE_STATUS, RECORDING_LIST
from streamline_bridge.http.routers import console, recordings, sendspin, status, stream, transport
from streamline_bridge.recording import RecordingError, recording_capabilities
from streamline_bridge.sources import SourceSelectionError

if TYPE_CHECKING:
    from fastapi.routing import APIRoute
    from starlette.types import Lifespan

    from streamline_bridge.http.services import Services


class BridgeApi(FastAPI):
    """Publish the example payloads and the errors of this app in the generated contract."""

    def openapi(self) -> dict[str, Any]:
        schema = super().openapi()
        # FastAPI drops null values while it encodes the document, so the examples join it afterwards.
        examples = {
            "BridgeStatus": BRIDGE_STATUS,
            "RecordingCapabilities": recording_capabilities().model_dump(),
            "RecordingList": RECORDING_LIST,
        }
        for name, example in examples.items():
            schema["components"]["schemas"][name]["examples"] = [example]
        # FastAPI declares its 422 for every request that it validates. This app answers with 400.
        error = {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}
        for path in schema["paths"].values():
            for operation in path.values():
                if operation["responses"].pop("422", None):
                    operation["responses"]["400"] = {"description": "Bad Request", "content": error}
        return schema


def operation_id(route: APIRoute) -> str:
    return route.name


def make_app(services: Services, lifespan: Lifespan[FastAPI] | None = None) -> FastAPI:
    app = BridgeApi(
        title="StreamLine bridge API",
        version="2.0.0",
        docs_url=None,
        redoc_url=None,
        openapi_url="/api/openapi.json",
        generate_unique_id_function=operation_id,
        lifespan=lifespan,
        exception_handlers={
            HTTPException: errors.http_error,
            413: errors.body_too_large,
            RequestValidationError: errors.invalid_request,
            RecordingError: errors.recording_error,
            SourceSelectionError: errors.source_error,
        },
    )
    app.state.services = services
    app.add_middleware(RequestBodyLimitMiddleware, max_body_size=errors.MAX_BODY_BYTES)
    for feature in (status, transport, sendspin, stream, recordings, console):
        app.include_router(feature.router)
    return app
