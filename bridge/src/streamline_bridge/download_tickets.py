"""One-use tickets that let a browser download a recording without the bridge API token."""

import secrets
import threading
import time
from typing import TYPE_CHECKING

from cachetools import TTLCache

if TYPE_CHECKING:
    from collections.abc import Callable

TICKET_SECONDS = 60
MAX_TICKETS = 128


class DownloadTickets:
    """Remember which recording each unused ticket is for, until it expires or newer ones displace it."""

    def __init__(self, timer: Callable[[], float] = time.monotonic) -> None:
        self._lock = threading.Lock()
        self._recordings: TTLCache[str, str] = TTLCache(MAX_TICKETS, TICKET_SECONDS, timer)

    def issue(self, recording_id: str) -> str:
        ticket = secrets.token_urlsafe(24)
        with self._lock:
            self._recordings[ticket] = recording_id
        return ticket

    def redeem(self, ticket: str, recording_id: str) -> bool:
        """Use up a ticket, and report whether it was for this recording."""
        with self._lock:
            return self._recordings.pop(ticket, None) == recording_id
