import json
import os
import wave
from typing import TYPE_CHECKING

import pytest
from clocks import fixed_date
from recording_fixtures import payload

from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.recording import RecordingStore
from streamline_bridge.recording.wav import WavRecordingFile
from streamline_bridge.refusal import RefusedError
from streamline_bridge.wav import wav_header

if TYPE_CHECKING:
    from pathlib import Path


def test_startup_repairs_a_part_file_and_marks_it_interrupted(tmp_path: Path) -> None:
    recording_id = "20260711T120000Z-rare-album-abcdef"
    part = tmp_path / f".{recording_id}.wav.part"
    part.write_bytes(wav_header(0) + payload(123) + b"x")

    store = RecordingStore(tmp_path, now=fixed_date)

    saved = store.list_saved()
    assert len(saved) == 1
    assert saved[0].state == "interrupted"
    assert saved[0].frames == DEFAULT_FORMAT.frames_per_packet
    assert not part.exists()
    opened = store.open_file(recording_id)
    with opened.source, wave.open(opened.source, "rb") as recording:
        assert recording.getnframes() == DEFAULT_FORMAT.frames_per_packet


def test_recording_ids_cannot_escape_the_owned_directory(tmp_path: Path) -> None:
    store = RecordingStore(tmp_path, now=fixed_date)
    with pytest.raises(ValueError, match="not a recording id"):
        store.open_file("../outside")


@pytest.mark.parametrize("manifest", [None, b"", b"{}", b"not JSON"])
def test_startup_rebuilds_a_missing_or_damaged_manifest_from_the_wav(tmp_path: Path, manifest: bytes | None) -> None:
    recording_id = "20260711T120000Z-rare-album-abcdef"
    (tmp_path / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
    if manifest is not None:
        (tmp_path / f"{recording_id}.json").write_bytes(manifest)

    saved = RecordingStore(tmp_path, now=fixed_date).list_saved()

    assert [recording.title for recording in saved] == ["Rare Album"]
    assert saved[0].frames == DEFAULT_FORMAT.frames_per_packet
    assert saved[0].state == "interrupted"


def test_startup_keeps_what_a_manifest_says(tmp_path: Path) -> None:
    recording_id = "20260711T120000Z-rare-album-abcdef"
    (tmp_path / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
    store = RecordingStore(tmp_path, now=fixed_date)
    recording = store.list_saved()[0].model_copy(update={"title": "Rare album, side B", "state": "complete"})
    store.save_manifest(recording)

    assert RecordingStore(tmp_path, now=fixed_date).list_saved() == [recording]


INTACT = wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123)


@pytest.mark.parametrize(
    "content",
    [
        pytest.param(b"", id="empty"),
        pytest.param(b"RIFF", id="cut in its header"),
        pytest.param(b"not a WAV file", id="other file"),
        pytest.param(wav_header(0), id="no audio"),
        pytest.param(INTACT[:17] + b"\x10" + INTACT[18:], id="damaged size"),
        pytest.param(INTACT[:-4], id="cut in its audio"),
        pytest.param(INTACT + b"more", id="too long"),
    ],
)
def test_startup_leaves_out_a_file_that_is_not_a_recording(tmp_path: Path, content: bytes) -> None:
    (tmp_path / "20260711T120000Z-rare-album-abcdef.wav").write_bytes(content)

    assert RecordingStore(tmp_path, now=fixed_date).list_saved() == []


def test_startup_keeps_a_manifest_that_it_cannot_rebuild(tmp_path: Path) -> None:
    recording_id = "20260711T120000Z-rare-album-abcdef"
    wav_path, manifest_path = tmp_path / f"{recording_id}.wav", tmp_path / f"{recording_id}.json"
    wav_path.write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
    RecordingStore(tmp_path, now=fixed_date)
    manifest = manifest_path.read_bytes()

    # The store refuses a file with a second name.
    os.link(manifest_path, tmp_path / "second name")
    manifest_path.write_bytes(b"kept as it is")
    RecordingStore(tmp_path, now=fixed_date)
    assert manifest_path.read_bytes() == b"kept as it is"

    manifest_path.unlink()
    manifest_path.write_bytes(manifest)
    wav_path.write_bytes(wav_path.read_bytes()[:-4])
    RecordingStore(tmp_path, now=fixed_date)
    assert manifest_path.read_bytes() == manifest


def test_startup_titles_a_recording_whose_id_holds_no_words(tmp_path: Path) -> None:
    (tmp_path / "a---b.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))

    assert RecordingStore(tmp_path, now=fixed_date).list_saved()[0].title == "Recovered recording"


def test_repeated_directory_scans_see_new_recordings(tmp_path: Path) -> None:
    store = RecordingStore(tmp_path, now=fixed_date)
    assert store.list_saved() == []
    recording_id = "20260711T120000Z-rare-album-abcdef"
    (tmp_path / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))

    store.recover()

    assert len(store.list_saved()) == 1


def test_store_refuses_a_symlink_root(tmp_path: Path) -> None:
    base = tmp_path
    target = base / "target"
    target.mkdir()
    link = base / "recordings"
    link.symlink_to(target, target_is_directory=True)

    with pytest.raises(NotADirectoryError):
        RecordingStore(link)


def test_part_creation_does_not_follow_a_precreated_symlink(tmp_path: Path) -> None:
    sentinel = tmp_path / "sentinel"
    sentinel.write_text("keep me", encoding="utf-8")
    store = RecordingStore(tmp_path, now=fixed_date)
    paths = store.paths("20260711T120000Z-rare-album-abcdef")
    paths.part.symlink_to(sentinel)

    with pytest.raises(FileExistsError):
        WavRecordingFile(store, paths)

    assert sentinel.read_text(encoding="utf-8") == "keep me"


def test_download_does_not_follow_a_recording_symlink(tmp_path: Path) -> None:
    sentinel = tmp_path / "sentinel"
    sentinel.write_text("private host data", encoding="utf-8")
    store = RecordingStore(tmp_path, now=fixed_date)
    recording_id = "20260711T120000Z-rare-album-abcdef"
    store.paths(recording_id).wav.symlink_to(sentinel)

    with pytest.raises(RefusedError):
        store.open_file(recording_id)


def test_recovery_does_not_modify_a_hard_linked_file(tmp_path: Path) -> None:
    sentinel = tmp_path / "sentinel"
    sentinel.write_bytes(wav_header(0) + payload(123) + b"unaligned")
    linked_part = tmp_path / ".20260711T120000Z-rare-album-abcdef.wav.part"
    os.link(sentinel, linked_part)

    RecordingStore(tmp_path, now=fixed_date)

    assert sentinel.read_bytes() == wav_header(0) + payload(123) + b"unaligned"


def test_untrusted_manifest_is_bounded_and_validated(tmp_path: Path) -> None:
    recording_id = "20260711T120000Z-rare-album-abcdef"
    wav_path = tmp_path / f"{recording_id}.wav"
    wav_path.write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
    store = RecordingStore(tmp_path, now=fixed_date)
    manifest_path = tmp_path / f"{recording_id}.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest["title"] = {"not": "a string"}
    manifest_path.write_text(json.dumps(manifest), encoding="utf-8")

    assert store.list_saved() == []

    manifest["title"] = "Rare album"
    manifest["source"] = "device.local"
    manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
    assert store.list_saved() == []

    manifest_path.write_bytes(b"x" * (64 * 1024 + 1))
    assert store.list_saved() == []


def test_store_keeps_using_the_pinned_directory_after_path_replacement(tmp_path: Path) -> None:
    root = tmp_path / "recordings"
    store = RecordingStore(root, now=fixed_date)
    pinned = tmp_path / "pinned"
    root.rename(pinned)
    root.mkdir()
    paths = store.paths("20260711T120000Z-rare-album-abcdef")

    output = WavRecordingFile(store, paths)
    output.append(payload(123))
    output.finalize()

    assert (pinned / paths.wav.name).is_file()
    assert list(root.iterdir()) == []
