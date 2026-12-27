"""What the recording test modules share."""

from typing import TYPE_CHECKING

from waiting import wait_until

from streamline_bridge.protocol import DEFAULT_FORMAT

if TYPE_CHECKING:
    from streamline_bridge.api_models import RecordingSnapshot
    from streamline_bridge.recording import RecordingService


def payload(sample: int) -> bytes:
    return sample.to_bytes(2, "little", signed=True) * (DEFAULT_FORMAT.payload_bytes // 2)


def wait_for_saved(recordings: RecordingService) -> RecordingSnapshot:
    wait_until(lambda: recordings.list().saved, "the recording is saved")
    return recordings.list().saved[0]
