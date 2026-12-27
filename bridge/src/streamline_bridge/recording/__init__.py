"""Lossless packet-timeline recording and durable WAV storage.

The package splits recording into one module per job: `model` holds what the
others share, `wav` the part-file writer, `store` the pinned directory,
`session` the timeline policy, and `service` the orchestration. This module
is the public surface; consumers import from here.
"""

from streamline_bridge.recording.model import RecordingError, recording_capabilities
from streamline_bridge.recording.service import RecordingService
from streamline_bridge.recording.store import OpenedRecording, RecordingStore

__all__ = ["OpenedRecording", "RecordingError", "RecordingService", "RecordingStore", "recording_capabilities"]
