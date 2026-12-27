"""Clocks that stand still until a test moves them."""

from datetime import UTC, datetime


class FakeTime:
    """Seconds since an unknown start, as `time.monotonic` gives them."""

    def __init__(self) -> None:
        self.value = 0.0

    def __call__(self) -> float:
        return self.value

    def advance(self, seconds: float) -> None:
        self.value += seconds


def fixed_date() -> datetime:
    return datetime(2026, 7, 11, 12, 0, tzinfo=UTC)
