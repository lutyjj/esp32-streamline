"""Publishing of the sources to Music Assistant over Sendspin."""

from http import HTTPStatus

from fastapi import APIRouter, Depends, HTTPException

from streamline_bridge.api_models import SendspinPairingToken, SendspinSnapshot, SourceIdentity
from streamline_bridge.http.auth import require_token
from streamline_bridge.http.errors import error_responses
from streamline_bridge.http.services import ServicesDep
from streamline_bridge.refusal import RefusedError

router = APIRouter()


@router.get("/api/sendspin", summary="Read the Music Assistant Sendspin connection of every published source")
def get_sendspin(services: ServicesDep) -> SendspinSnapshot:
    if services.sendspin is None:
        return SendspinSnapshot(enabled=False, server_url="", sources=[])
    return services.sendspin.snapshot()


@router.post(
    "/api/sendspin/sources/{source}/pairing-token",
    status_code=201,
    summary="Replace a source's Sendspin pairing secret and return its pairing token",
    dependencies=[Depends(require_token)],
    responses=error_responses(401, 404, 503),
)
def create_sendspin_pairing_token(source: SourceIdentity, services: ServicesDep) -> SendspinPairingToken:
    if services.sendspin is None:
        raise HTTPException(
            503,
            "Sendspin publishing is disabled. Set sendspin_server_url in the Home Assistant app configuration "
            "(or STREAMLINE_SENDSPIN_SERVER_URL), then restart the bridge.",
        )
    try:
        return services.sendspin.create_pairing_token(source)
    except LookupError as exc:
        raise RefusedError(HTTPStatus.NOT_FOUND, str(exc), "source") from exc
    except TimeoutError as exc:
        raise HTTPException(
            503,
            "The bridge did not create the pairing token in time, and an earlier token may no longer work. "
            "Create a new pairing token.",
        ) from exc
