"""The state of the bridge, its health and the check of its token."""

from fastapi import APIRouter, Depends
from fastapi.responses import PlainTextResponse

from streamline_bridge.api_models import BridgeStatus, UnlockResult
from streamline_bridge.http.auth import require_token
from streamline_bridge.http.errors import error_responses
from streamline_bridge.http.routers.sendspin import get_sendspin
from streamline_bridge.http.services import ServicesDep

router = APIRouter()


@router.get("/status", summary="Read bridge and source status")
def get_bridge_status(services: ServicesDep) -> BridgeStatus:
    return BridgeStatus(
        bridge_version=services.version,
        api_token_configured=services.api_token is not None,
        public_url=services.public_url,
        sources=services.sources.snapshot(),
        transport=services.transport.snapshot(),
        sendspin=get_sendspin(services),
    )


@router.get(
    "/health",
    summary="Check bridge health",
    response_class=PlainTextResponse,
    responses={503: {"content": {"text/plain": {}}}},
)
def get_bridge_health(services: ServicesDep) -> PlainTextResponse:
    return PlainTextResponse("ok\n") if services.healthy() else PlainTextResponse("unhealthy\n", 503)


@router.post(
    "/api/unlock",
    summary="Check the bridge API token",
    dependencies=[Depends(require_token)],
    responses=error_responses(401, 503),
)
def unlock_bridge() -> UnlockResult:
    return UnlockResult(ok=True)
