"""What every part of the recorder shares: the limits, the error, and the names of files."""

import re
import unicodedata
from datetime import UTC, datetime

from streamline_bridge.api_models import (
    MAX_TITLE_CHARS,
    RECORDING_ID_PATTERN,
    RecordingCapabilities,
    RecordingFormat,
    RecordingLimits,
)
from streamline_bridge.protocol import DEFAULT_FORMAT

DEFAULT_RECORDING_LIMITS = RecordingLimits(
    max_duration_seconds=4 * 60 * 60,
    max_gap_seconds=5 * 60,
    min_free_bytes=256 * 1024 * 1024,
    queue_chunks=1024,
    max_title_chars=MAX_TITLE_CHARS,
)


class RecordingError(Exception):
    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code
        self.message = message


def recording_capabilities(limits: RecordingLimits = DEFAULT_RECORDING_LIMITS) -> RecordingCapabilities:
    return RecordingCapabilities(
        format=RecordingFormat(
            container="wav",
            codec="pcm_s16le",
            sample_rate=DEFAULT_FORMAT.rate,
            channels=DEFAULT_FORMAT.channels,
            bits_per_sample=DEFAULT_FORMAT.bits,
            bytes_per_second=DEFAULT_FORMAT.rate * DEFAULT_FORMAT.frame_bytes,
        ),
        limits=limits,
    )


def utc_now() -> datetime:
    return datetime.now(UTC).replace(microsecond=0)


def slug(title: str) -> str:
    normalized = unicodedata.normalize("NFKD", title).encode("ascii", "ignore").decode().lower()
    return re.sub(r"[^a-z0-9]+", "-", normalized).strip("-")[:48] or "recording"


def title_from_id(recording_id: str) -> str:
    words = filter(None, recording_id.split("-")[1:-1])
    return " ".join(words).title()[:MAX_TITLE_CHARS] or "Recovered recording"


def validate_id(recording_id: str) -> None:
    if not re.fullmatch(RECORDING_ID_PATTERN, recording_id):
        raise RecordingError("not-found", "Recording not found. Refresh the recording list.")
