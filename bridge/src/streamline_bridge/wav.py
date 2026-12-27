"""The WAV header of a finished recording and of a live stream."""

import struct

from streamline_bridge.protocol import DEFAULT_FORMAT, PcmFormat

WAV_HEADER = struct.Struct("<4sI4s4sIHHIIHH4sI")
UNKNOWN_BYTES = 0xFFFFFFFF
# What the RIFF size counts next to the audio.
RIFF_OVERHEAD_BYTES = WAV_HEADER.size - 8


def wav_header(data_bytes: int | None = None, pcm_format: PcmFormat = DEFAULT_FORMAT) -> bytes:
    """Build the header for ``data_bytes`` of audio, or for a stream whose length is unknown."""
    if data_bytes is not None and not 0 <= data_bytes <= UNKNOWN_BYTES - RIFF_OVERHEAD_BYTES:
        raise ValueError("WAV data size is outside the RIFF limit")
    return WAV_HEADER.pack(
        b"RIFF",
        UNKNOWN_BYTES if data_bytes is None else data_bytes + RIFF_OVERHEAD_BYTES,
        b"WAVE",
        b"fmt ",
        16,
        1,
        pcm_format.channels,
        pcm_format.rate,
        pcm_format.rate * pcm_format.frame_bytes,
        pcm_format.frame_bytes,
        pcm_format.bits,
        b"data",
        UNKNOWN_BYTES if data_bytes is None else data_bytes,
    )
