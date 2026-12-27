"""What the routes use of the rest of the bridge."""

from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Annotated, Protocol

from fastapi import Depends, Request

from streamline_bridge.http.download_tickets import DownloadTickets

if TYPE_CHECKING:
    from collections.abc import Callable

    from streamline_bridge.api_models import SendspinPairingToken, SendspinSnapshot
    from streamline_bridge.pipeline import AudioPipeline
    from streamline_bridge.recording import RecordingService
    from streamline_bridge.sources import SourceRegistry
    from streamline_bridge.transport import TransportControl


class SendspinControl(Protocol):
    def snapshot(self) -> SendspinSnapshot: ...
    def create_pairing_token(self, source: str) -> SendspinPairingToken: ...


@dataclass(frozen=True, kw_only=True)
class Services:
    version: str
    sources: SourceRegistry[AudioPipeline]
    recordings: RecordingService
    transport: TransportControl
    sendspin: SendspinControl | None = None
    api_token: str | None = None
    public_url: str = ""
    healthy: Callable[[], bool] = lambda: True
    download_tickets: DownloadTickets = field(default_factory=DownloadTickets)


async def services_of(request: Request) -> Services:
    services = request.app.state.services
    assert isinstance(services, Services)
    return services


ServicesDep = Annotated[Services, Depends(services_of)]
