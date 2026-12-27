from typing import TYPE_CHECKING

import pytest
from clocks import fixed_date
from recording_fixtures import payload

from streamline_bridge.recording import RecordingService, RecordingStore

if TYPE_CHECKING:
    from pathlib import Path

    from source_fixtures import Connect

    from streamline_bridge.sources import Source, SourceRegistry


def test_one_active_session_per_source_but_other_sources_remain_independent(
    recordings: RecordingService, connect: Connect, sources: SourceRegistry, source: Source
) -> None:
    first = recordings.start("192.0.2.10", "First")
    with pytest.raises(Exception, match="already recording"):
        recordings.start("192.0.2.10", "Duplicate")
    other = connect(sources, "192.0.2.11").source
    second = recordings.start("192.0.2.11", "Second")
    source.pipeline.ingest(1, payload(1))
    other.pipeline.ingest(1, payload(2))

    assert recordings.stop(first.id).state == "complete"
    assert recordings.stop(second.id).state == "complete"


def test_tls_key_identity_is_persisted_and_valid_after_store_reopen(
    connect: Connect, sources: SourceRegistry, recordings: RecordingService, tmp_path: Path
) -> None:
    key_id = "eli1-00112233445566778899aabbccddeeff"
    source = connect(sources, key_id, peer_ip="192.0.2.20", transport="tls-psk").source
    started = recordings.start(key_id, "Encrypted source")
    source.pipeline.ingest(1, payload(123))

    stopped = recordings.stop(started.id)
    reopened = RecordingStore(tmp_path, now=fixed_date)

    assert stopped.source == key_id
    assert reopened.list_saved()[0].source == key_id
    opened = reopened.open_file(started.id)
    with opened.source:
        assert opened.source.read(4) == b"RIFF"
    reopened.delete(started.id)
    assert reopened.list_saved() == []
