"""Behavioral tests for decoding audio files into stereo float frames."""

from pathlib import Path

import numpy as np

from streamline_tools.analysis.decode import read_raw_s16le
from streamline_tools.analysis.signal import CHANNELS


def test_decodes_int16_to_normalized_floats(tmp_path: Path) -> None:
    samples = np.array([0, 16384, -32768, 32767], dtype="<i2")
    path = tmp_path / "capture.raw"
    samples.tofile(path)
    decoded = read_raw_s16le(path)
    assert decoded.shape == (2, CHANNELS)
    expected = np.array([[0.0, 0.5], [-1.0, 32767 / 32768.0]])
    np.testing.assert_allclose(decoded, expected, atol=1e-6)


def test_drops_a_trailing_partial_frame(tmp_path: Path) -> None:
    samples = np.array([0, 16384, -32768, 32767, 100], dtype="<i2")  # odd count
    path = tmp_path / "capture.raw"
    samples.tofile(path)
    decoded = read_raw_s16le(path)
    assert decoded.shape == (2, CHANNELS)  # the stray sample is discarded
