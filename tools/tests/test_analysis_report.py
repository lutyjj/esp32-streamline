"""Behavioral tests for typed-result formatting.

The CLI renders typed results; formatting must read those fields, not recompute.
"""

from streamline_tools.analysis.measure import BandDelta, ChannelStats, MidSideBalance
from streamline_tools.analysis.report import (
    format_basic_stats,
    format_frequency_delta,
    format_mid_side,
    format_transform_score,
)
from streamline_tools.analysis.transform import TransformScore


def test_basic_stats_line_reads_from_the_dataclass() -> None:
    stats = ChannelStats(peak_dbfs=(-1.0, -2.0), rms_dbfs=(-10.0, -11.0), dc_offset=(0.001, -0.002), clips=7)
    line = format_basic_stats("capture", stats)
    assert "capture" in line
    assert "clips=7" in line
    assert "peak L/R= -1.00/ -2.00" in line


def test_mid_side_line_reads_from_the_dataclass() -> None:
    line = format_mid_side("reference", MidSideBalance(mid_rms_dbfs=-12.5, side_minus_mid_db=-3.25))
    assert "mid_rms= -12.50" in line
    assert "side-mid= -3.25" in line


def test_transform_score_line_reads_from_the_dataclass() -> None:
    line = format_transform_score(TransformScore(name="swap_lr", nrmse=0.123, corr=0.987, gains=(1.5, 0.5)))
    assert "swap_lr" in line
    assert "nrmse= 0.123" in line
    assert "corr= 0.9870" in line


def test_frequency_delta_line_reads_from_the_dataclass() -> None:
    line = format_frequency_delta(BandDelta(lo=20.0, hi=60.0, capture_minus_reference_db=4.2))
    assert "20-60" in line
    assert "+4.20 dB" in line
