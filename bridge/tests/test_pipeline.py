from source_fixtures import make_pipeline

AUDIO = b"\x01\x00\x02\x00" * 256


def test_signal_follows_the_latest_packet_and_resets_with_the_session() -> None:
    pipeline = make_pipeline()
    assert pipeline.snapshot().signal is None

    pipeline.ingest(1, AUDIO)
    assert pipeline.snapshot().signal == "present"
    pipeline.ingest(2, b"")
    assert pipeline.snapshot().signal == "absent"

    pipeline.reset_source_session()
    assert pipeline.snapshot().signal is None
