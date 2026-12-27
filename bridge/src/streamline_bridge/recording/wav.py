"""Stream PCM into a repairable WAV part file and publish it atomically."""

import os
from typing import TYPE_CHECKING, BinaryIO

from streamline_bridge.protocol import DEFAULT_FORMAT, PcmFormat
from streamline_bridge.wav import WAV_HEADER, wav_header

if TYPE_CHECKING:
    from streamline_bridge.recording.store import RecordingPaths, RecordingStore


def complete_wav(output: BinaryIO, pcm_format: PcmFormat) -> int:
    """Cut a part file to whole frames, give it its final header, and return its bytes of audio."""
    data_bytes = max(0, output.seek(0, os.SEEK_END) - WAV_HEADER.size)
    data_bytes -= data_bytes % pcm_format.frame_bytes
    header = wav_header(data_bytes, pcm_format)
    output.truncate(WAV_HEADER.size + data_bytes)
    output.seek(0)
    output.write(header)
    output.flush()
    os.fsync(output.fileno())
    return data_bytes


class WavRecordingFile:
    """One part file that takes PCM until it is published or discarded."""

    def __init__(self, store: RecordingStore, paths: RecordingPaths, pcm_format: PcmFormat = DEFAULT_FORMAT) -> None:
        self._store = store
        self._paths = paths
        self._format = pcm_format
        self._file = os.fdopen(store.create_part(paths), "w+b")
        self._file.write(wav_header(0, pcm_format))
        self.data_bytes = 0

    def append(self, payload: bytes) -> None:
        if len(payload) % self._format.frame_bytes:
            raise ValueError("PCM payload is not frame-aligned")
        self.data_bytes += self._file.write(payload)

    def finalize(self) -> None:
        self.data_bytes = complete_wav(self._file, self._format)
        self._file.close()
        self._store.publish_part(self._paths)

    def discard(self) -> None:
        self._file.close()
        self._store.discard_part(self._paths)

    def close_for_recovery(self) -> None:
        if self._file.closed:
            return
        self._file.flush()
        os.fsync(self._file.fileno())
        self._file.close()
