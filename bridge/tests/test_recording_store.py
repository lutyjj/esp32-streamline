import json
import os
import tempfile
import unittest
import wave
from pathlib import Path

from recording_fixtures import FixedTime, payload

from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.recording import RecordingError, RecordingStore
from streamline_bridge.recording.wav import WavRecordingFile
from streamline_bridge.wav import wav_header


class RecordingStoreTests(unittest.TestCase):
    """Storage boundary: recovery, untrusted artifacts, and the pinned root."""

    def test_startup_repairs_a_part_file_and_marks_it_interrupted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            recording_id = "20260711T120000Z-rare-album-abcdef"
            part = root / f".{recording_id}.wav.part"
            part.write_bytes(wav_header(0) + payload(123) + b"x")

            store = RecordingStore(root, now=FixedTime())

            saved = store.list_saved()
            self.assertEqual(len(saved), 1)
            self.assertEqual(saved[0].state, "interrupted")
            self.assertEqual(saved[0].frames, DEFAULT_FORMAT.frames_per_packet)
            self.assertFalse(part.exists())
            opened = store.open_file(recording_id)
            with opened.source, wave.open(opened.source, "rb") as recording:
                self.assertEqual(recording.getnframes(), DEFAULT_FORMAT.frames_per_packet)

    def test_recording_ids_cannot_escape_the_owned_directory(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            store = RecordingStore(Path(tmp), now=FixedTime())
            with self.assertRaisesRegex(Exception, "not found"):
                store.open_file("../outside")

    def test_startup_rebuilds_a_missing_or_damaged_manifest_from_the_wav(self) -> None:
        recording_id = "20260711T120000Z-rare-album-abcdef"
        for manifest in (None, b"", b"{}", b"not JSON"):
            with self.subTest(manifest), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
                if manifest is not None:
                    (root / f"{recording_id}.json").write_bytes(manifest)

                saved = RecordingStore(root, now=FixedTime()).list_saved()

                self.assertEqual([recording.title for recording in saved], ["Rare Album"])
                self.assertEqual(saved[0].frames, DEFAULT_FORMAT.frames_per_packet)
                self.assertEqual(saved[0].state, "interrupted")

    def test_startup_keeps_what_a_manifest_says(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            recording_id = "20260711T120000Z-rare-album-abcdef"
            (root / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
            store = RecordingStore(root, now=FixedTime())
            recording = store.list_saved()[0].model_copy(update={"title": "Rare album, side B", "state": "complete"})
            store.save_manifest(recording)

            self.assertEqual(RecordingStore(root, now=FixedTime()).list_saved(), [recording])

    def test_startup_leaves_out_a_file_that_is_not_a_recording(self) -> None:
        intact = wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123)
        damaged_size = intact[:17] + b"\x10" + intact[18:]
        for content in (b"", b"RIFF", b"not a WAV file", wav_header(0), damaged_size, intact[:-4], intact + b"more"):
            with self.subTest(content[:24]), tempfile.TemporaryDirectory() as tmp:
                (Path(tmp) / "20260711T120000Z-rare-album-abcdef.wav").write_bytes(content)

                self.assertEqual(RecordingStore(Path(tmp), now=FixedTime()).list_saved(), [])

    def test_startup_keeps_a_manifest_that_it_cannot_rebuild(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            recording_id = "20260711T120000Z-rare-album-abcdef"
            wav_path, manifest_path = root / f"{recording_id}.wav", root / f"{recording_id}.json"
            wav_path.write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
            RecordingStore(root, now=FixedTime())
            manifest = manifest_path.read_bytes()

            # The store refuses a file with a second name.
            os.link(manifest_path, root / "second name")
            manifest_path.write_bytes(b"kept as it is")
            RecordingStore(root, now=FixedTime())
            self.assertEqual(manifest_path.read_bytes(), b"kept as it is")

            manifest_path.unlink()
            manifest_path.write_bytes(manifest)
            wav_path.write_bytes(wav_path.read_bytes()[:-4])
            RecordingStore(root, now=FixedTime())
            self.assertEqual(manifest_path.read_bytes(), manifest)

    def test_startup_titles_a_recording_whose_id_holds_no_words(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "a---b.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))

            self.assertEqual(RecordingStore(Path(tmp), now=FixedTime()).list_saved()[0].title, "Recovered recording")

    def test_repeated_directory_scans_see_new_recordings(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            store = RecordingStore(root, now=FixedTime())
            self.assertEqual(store.list_saved(), [])
            recording_id = "20260711T120000Z-rare-album-abcdef"
            (root / f"{recording_id}.wav").write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))

            store.recover()

            self.assertEqual(len(store.list_saved()), 1)

    def test_store_refuses_a_symlink_root(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            target = base / "target"
            target.mkdir()
            link = base / "recordings"
            link.symlink_to(target, target_is_directory=True)

            with self.assertRaises(RecordingError):
                RecordingStore(link)

    def test_part_creation_does_not_follow_a_precreated_symlink(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sentinel = root / "sentinel"
            sentinel.write_text("keep me", encoding="utf-8")
            store = RecordingStore(root, now=FixedTime())
            paths = store.paths("20260711T120000Z-rare-album-abcdef")
            paths.part.symlink_to(sentinel)

            with self.assertRaises(OSError):
                WavRecordingFile(store, paths)

            self.assertEqual(sentinel.read_text(encoding="utf-8"), "keep me")

    def test_download_does_not_follow_a_recording_symlink(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sentinel = root / "sentinel"
            sentinel.write_text("private host data", encoding="utf-8")
            store = RecordingStore(root, now=FixedTime())
            recording_id = "20260711T120000Z-rare-album-abcdef"
            store.paths(recording_id).wav.symlink_to(sentinel)

            with self.assertRaises(RecordingError):
                store.open_file(recording_id)

    def test_recovery_does_not_modify_a_hard_linked_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sentinel = root / "sentinel"
            sentinel.write_bytes(wav_header(0) + payload(123) + b"unaligned")
            linked_part = root / ".20260711T120000Z-rare-album-abcdef.wav.part"
            os.link(sentinel, linked_part)

            RecordingStore(root, now=FixedTime())

            self.assertEqual(sentinel.read_bytes(), wav_header(0) + payload(123) + b"unaligned")

    def test_untrusted_manifest_is_bounded_and_validated(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            recording_id = "20260711T120000Z-rare-album-abcdef"
            wav_path = root / f"{recording_id}.wav"
            wav_path.write_bytes(wav_header(DEFAULT_FORMAT.payload_bytes) + payload(123))
            store = RecordingStore(root, now=FixedTime())
            manifest_path = root / f"{recording_id}.json"
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            manifest["title"] = {"not": "a string"}
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")

            self.assertEqual(store.list_saved(), [])

            manifest["title"] = "Rare album"
            manifest["source"] = "device.local"
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            self.assertEqual(store.list_saved(), [])

            manifest_path.write_bytes(b"x" * (64 * 1024 + 1))
            self.assertEqual(store.list_saved(), [])

    def test_store_keeps_using_the_pinned_directory_after_path_replacement(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            root = base / "recordings"
            store = RecordingStore(root, now=FixedTime())
            pinned = base / "pinned"
            root.rename(pinned)
            root.mkdir()
            paths = store.paths("20260711T120000Z-rare-album-abcdef")

            output = WavRecordingFile(store, paths)
            output.append(payload(123))
            output.finalize()

            self.assertTrue((pinned / paths.wav.name).is_file())
            self.assertEqual(list(root.iterdir()), [])
