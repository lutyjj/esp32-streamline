"""Behavioral tests for decoding audio files into stereo float frames."""

import wave
from pathlib import Path

import numpy as np
import pytest

from streamline_tools.analysis.decode import decode
from streamline_tools.analysis.signal import CHANNELS, SAMPLE_RATE


def test_decodes_int16_to_normalized_floats(tmp_path: Path) -> None:
    samples = np.array([0, 16384, -32768, 32767], dtype="<i2")
    path = tmp_path / "capture.raw"
    samples.tofile(path)
    decoded = decode(path)
    assert decoded.shape == (2, CHANNELS)
    expected = np.array([[0.0, 0.5], [-1.0, 32767 / 32768.0]])
    np.testing.assert_allclose(decoded, expected, atol=1e-6)


def test_drops_a_trailing_partial_frame(tmp_path: Path) -> None:
    samples = np.array([0, 16384, -32768, 32767, 100], dtype="<i2")  # odd count
    path = tmp_path / "capture.raw"
    samples.tofile(path)
    decoded = decode(path)
    assert decoded.shape == (2, CHANNELS)  # the stray sample is discarded


def test_brings_a_wav_to_the_rate_and_channels_of_the_analysis(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    path = Path("19:44.wav")
    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(44_100)
        file.writeframes(np.full(44_100, 16384, "<i2").tobytes())

    decoded = decode(path)

    assert decoded.shape == (SAMPLE_RATE, CHANNELS)
    # A mono signal keeps its power, so each of the two channels has half of it.
    np.testing.assert_allclose(decoded[1_000:-1_000], 0.5 * np.sqrt(0.5), atol=1e-3)


def test_reads_a_file_of_any_name_as_raw_when_told(tmp_path: Path) -> None:
    path = tmp_path / "capture.bin"
    np.array([16384, -16384], dtype="<i2").tofile(path)

    np.testing.assert_allclose(decode(path, raw=True), [[0.5, -0.5]])


def test_names_the_file_that_it_cannot_decode(tmp_path: Path) -> None:
    path = tmp_path / "capture.raw"
    path.write_bytes(b"x")

    with pytest.raises(SystemExit, match=r"cannot decode .*capture\.raw"):
        decode(path)
