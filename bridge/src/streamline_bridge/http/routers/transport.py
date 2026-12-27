"""The PCM transport: its mode and the keys of the devices."""

from http import HTTPStatus

from fastapi import APIRouter, Depends, HTTPException

from streamline_bridge.api_models import (
    TransportKeyDeleteResult,
    TransportKeyId,
    TransportKeyRequest,
    TransportKeyResult,
    TransportModeRequest,
    TransportSnapshot,
)
from streamline_bridge.http.auth import require_token
from streamline_bridge.http.errors import BODY_TOO_LARGE, error_responses
from streamline_bridge.http.services import ServicesDep
from streamline_bridge.refusal import RefusedError

router = APIRouter()
control = APIRouter(dependencies=[Depends(require_token)], responses=error_responses(401, 503))


@router.get("/api/transport", summary="Read PCM transport listeners, key ids, and authentication counters")
def get_transport(services: ServicesDep) -> TransportSnapshot:
    return services.transport.snapshot()


@control.put(
    "/api/transport/mode",
    summary="Select the PCM listener mode, dropping live connections on a change",
    responses=BODY_TOO_LARGE,
)
def set_transport_mode(body: TransportModeRequest, services: ServicesDep) -> TransportSnapshot:
    services.transport.set_tls_enabled(body.mode == "tls-psk")
    return services.transport.snapshot()


@control.put(
    "/api/transport/keys/{key_id}",
    status_code=201,
    summary="Provision or replace one device PCM transport key, closing a replaced key's live sessions",
    responses=error_responses(409) | BODY_TOO_LARGE,
)
def set_transport_key(key_id: TransportKeyId, body: TransportKeyRequest, services: ServicesDep) -> TransportKeyResult:
    try:
        services.transport.put_key(key_id, body.psk)
    except ValueError as exc:
        raise HTTPException(409, str(exc)) from exc
    return TransportKeyResult(key_id=key_id)


@control.delete(
    "/api/transport/keys/{key_id}",
    summary="Remove one device PCM transport key and close its live sessions",
    responses=error_responses(404),
)
def delete_transport_key(key_id: TransportKeyId, services: ServicesDep) -> TransportKeyDeleteResult:
    try:
        services.transport.delete_key(key_id)
    except ValueError as exc:
        raise RefusedError(HTTPStatus.NOT_FOUND, str(exc), "key_id") from exc
    return TransportKeyDeleteResult(deleted=key_id)


router.include_router(control)
