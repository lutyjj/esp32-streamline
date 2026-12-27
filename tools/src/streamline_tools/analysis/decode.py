"""Turn audio files into 48 kHz stereo float frames."""

import subprocess
from typing import TYPE_CHECKING, cast

import numpy as np

from .signal import CHANNELS, SAMPLE_RATE, FloatArray

if TYPE_CHECKING:
    from pathlib import Path

LAYOUT = ("-ar", str(SAMPLE_RATE), "-ac", str(CHANNELS))
RAW_SUFFIXES = {".raw", ".pcm", ".s16le"}


def decode(path: Path, *, raw: bool = False) -> FloatArray:
    """Decode a file with FFmpeg. A raw one holds s16le frames of the same rate and channels.

    FFmpeg reports a partial frame at the end of a raw file and leaves it out.
    """
    source = ("-f", "s16le", *LAYOUT) if raw or path.suffix.lower() in RAW_SUFFIXES else ()
    # Without the protocol, FFmpeg takes the text before a colon in the name for one.
    command = ["ffmpeg", "-v", "error", *source, "-i", f"file:{path}", "-map", "0:a:0", *LAYOUT, "-f", "f32le", "-"]
    decoded = subprocess.run(command, check=False, stdout=subprocess.PIPE)
    if decoded.returncode:
        raise SystemExit(f"cannot decode {path}")
    return cast("FloatArray", np.frombuffer(decoded.stdout, np.float32).reshape(-1, CHANNELS))
