"""Level analysis for interleaved stereo PCM packets."""

from __future__ import annotations

import math
import struct
from dataclasses import dataclass


@dataclass(frozen=True)
class LevelSnapshot:
    peak_left: int = 0
    peak_right: int = 0
    rms_left: int = 0
    rms_right: int = 0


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
    if frames == 0:
        return LevelSnapshot()
    return LevelSnapshot(
        peak_left,
        peak_right,
        math.isqrt(sum_sq_left // frames),
        math.isqrt(sum_sq_right // frames),
    )
