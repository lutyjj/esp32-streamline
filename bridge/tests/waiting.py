"""Waiting for what another thread or task does."""

import asyncio
import time
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Callable


def wait_until(condition: Callable[[], object], what: str, seconds: float = 5.0) -> None:
    """Wait for another thread. `what` names the condition in the failure."""
    deadline = time.monotonic() + seconds
    while not condition():
        assert time.monotonic() < deadline, what
        time.sleep(0.01)


async def eventually(condition: Callable[[], object], seconds: float = 10.0) -> None:
    """Wait for another task or thread, while the event loop runs."""
    async with asyncio.timeout(seconds):
        while not condition():
            await asyncio.sleep(0.01)
