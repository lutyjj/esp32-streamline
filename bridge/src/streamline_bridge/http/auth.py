"""The bridge API token, which every operation that changes something needs."""

import hmac
from typing import Annotated

from fastapi import HTTPException, Security
from fastapi.security import HTTPAuthorizationCredentials, HTTPBearer

from streamline_bridge.http.errors import api_error
from streamline_bridge.http.services import ServicesDep

Bearer = Annotated[
    HTTPAuthorizationCredentials | None, Security(HTTPBearer(auto_error=False, scheme_name="bearer_auth"))
]


def holds_token(services: ServicesDep, credentials: Bearer) -> bool:
    return (
        services.api_token is not None
        and credentials is not None
        and hmac.compare_digest(credentials.credentials.encode(), services.api_token.encode())
    )


def unauthorized(message: str) -> HTTPException:
    return api_error(401, "unauthorized", message, {"WWW-Authenticate": 'Bearer realm="StreamLine bridge"'})


async def require_token(services: ServicesDep, credentials: Bearer) -> None:
    if services.api_token is None:
        raise api_error(
            503,
            "control-disabled",
            "No bridge API token is set. Add api_token to the Home Assistant app configuration "
            "(or set STREAMLINE_API_TOKEN), then restart the bridge.",
        )
    if not holds_token(services, credentials):
        raise unauthorized("Enter the bridge API token configured on this bridge.")
