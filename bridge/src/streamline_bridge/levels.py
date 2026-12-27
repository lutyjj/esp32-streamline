"""Level analysis for interleaved stereo PCM packets."""

import math
import struct

from streamline_bridge.api_models import LevelSnapshot


def analyze_pcm16_stereo(payload: bytes) -> LevelSnapshot:
    """Measure one little-endian 16-bit stereo PCM packet."""
    peak_left = peak_right = 0
    sum_sq_left = sum_sq_right = 0
    frames = 0
    complete = payload[: len(payload) - (len(payload) % 4)]
    for left, right in struct.iter_unpack("<hh", complete):
        left_abs = abs(left)
        right_abs = abs(right)
        peak_left = max(peak_left, left_abs)
        peak_right = max(peak_right, right_abs)
        sum_sq_left += left_abs * left_abs
        sum_sq_right += right_abs * right_abs
        frames += 1
    return LevelSnapshot(
        peak_left=peak_left,
        peak_right=peak_right,
        rms_left=math.isqrt(sum_sq_left // max(1, frames)),
        rms_right=math.isqrt(sum_sq_right // max(1, frames)),
    )
