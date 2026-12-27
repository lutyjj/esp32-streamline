"""How the parts of the bridge refuse what a request asks."""

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from http import HTTPStatus


class RefusedError(Exception):
    """A request the bridge refuses: the reason, its HTTP status, and the request field at fault."""

    def __init__(self, status: HTTPStatus, reason: str, field: str | None = None) -> None:
        super().__init__(reason)
        self.status = status
        self.field = field
