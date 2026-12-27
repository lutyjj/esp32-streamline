from streamline_bridge.quality import QualityWindow


def test_window_ages_without_polling_and_includes_only_current_sixty_buckets() -> None:
    window = QualityWindow()
    assert window.snapshot(100.0).observed_seconds == 0
    window.record("missing_packets", 100.0)
    window.record("audio_packets", 101.0)
    window.record("silence_packets", 159.0)
    snapshot = window.snapshot(160.0)
    assert snapshot.observed_seconds == 60
    assert snapshot.missing_packets == 0
    assert snapshot.audio_packets == 1
    assert snapshot.silence_packets == 1
    assert window.snapshot(220.0).silence_packets == 0


def test_warmup_and_interruptions_remain_visible_between_status_polls() -> None:
    window = QualityWindow()
    window.record("audio_packets", 50.0)
    window.record("disconnects", 51.0)
    window.record("underruns", 52.0)
    window.record("audio_packets", 53.0)
    snapshot = window.snapshot(55.5)
    assert snapshot.observed_seconds == 5.5
    assert snapshot.audio_packets == 2
    assert snapshot.disconnects == 1
    assert snapshot.underruns == 1
