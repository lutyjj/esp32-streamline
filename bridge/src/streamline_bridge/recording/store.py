"""Own one pinned recording directory and its untrusted artifact lifecycle."""

import contextlib
import os
import secrets
import stat
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import TYPE_CHECKING, BinaryIO

from streamline_bridge.api_models import RecordingSnapshot
from streamline_bridge.protocol import DEFAULT_FORMAT, PcmFormat
from streamline_bridge.recording.model import RecordingError, slug, title_from_id, utc_now, validate_id
from streamline_bridge.recording.wav import complete_wav
from streamline_bridge.source_identity import RECOVERY_SOURCE_ID
from streamline_bridge.wav import WAV_HEADER, wav_header

if TYPE_CHECKING:
    from collections.abc import Callable
    from pathlib import Path

MAX_STORE_SCAN_ENTRIES = 10_000
MAX_LISTED_RECORDINGS = 1_000
MAX_MANIFEST_BYTES = 64 * 1024
# What the name, the file and the content of an entry that this store did not write can raise.
UNREADABLE = (OSError, RecordingError, ValueError)


@dataclass(frozen=True)
class RecordingPaths:
    recording_id: str
    part: Path
    wav: Path
    manifest: Path


@dataclass
class OpenedRecording:
    """One regular recording file opened without following links."""

    name: str
    size: int
    source: BinaryIO


class RecordingStore:
    """Own one pinned recording directory and its artifact lifecycle."""

    def __init__(
        self,
        root: Path,
        pcm_format: PcmFormat = DEFAULT_FORMAT,
        now: Callable[[], datetime] = utc_now,
    ) -> None:
        self.root = root
        self._format = pcm_format
        self._now = now
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
        flags = os.O_RDONLY | _os_flag("O_DIRECTORY") | _os_flag("O_NOFOLLOW") | _os_flag("O_CLOEXEC")
        try:
            self._directory = os.open(root, flags)
        except OSError as exc:
            raise RecordingError(
                "storage-unavailable", f"Recording directory must be a real writable directory: {root}"
            ) from exc
        if not stat.S_ISDIR(os.fstat(self._directory).st_mode) or not os.access(root, os.W_OK):
            os.close(self._directory)
            raise RecordingError("storage-unavailable", f"Recording directory is not writable: {root}")
        self.recover()

    def allocate(self, title: str) -> RecordingPaths:
        stamp = self._now().astimezone(UTC).strftime("%Y%m%dT%H%M%SZ")
        recording_id = f"{stamp}-{slug(title)}-{secrets.token_hex(16)}"
        return self.paths(recording_id)

    def paths(self, recording_id: str) -> RecordingPaths:
        validate_id(recording_id)
        return RecordingPaths(
            recording_id,
            self.root / f".{recording_id}.wav.part",
            self.root / f"{recording_id}.wav",
            self.root / f"{recording_id}.json",
        )

    def free_bytes(self) -> int:
        stats = os.fstatvfs(self._directory)
        return stats.f_bavail * stats.f_frsize

    def create_part(self, paths: RecordingPaths) -> int:
        return self._open(
            paths.part.name,
            os.O_RDWR | os.O_CREAT | os.O_EXCL,
            mode=0o600,
        )

    def publish_part(self, paths: RecordingPaths) -> None:
        os.replace(paths.part.name, paths.wav.name, src_dir_fd=self._directory, dst_dir_fd=self._directory)
        self._sync()

    def discard_part(self, paths: RecordingPaths) -> None:
        with contextlib.suppress(FileNotFoundError):
            os.unlink(paths.part.name, dir_fd=self._directory)

    def save_manifest(self, recording: RecordingSnapshot) -> None:
        paths = self.paths(recording.id)
        temporary_name = f".{recording.id}.{secrets.token_hex(16)}.json.part"
        descriptor = self._open(
            temporary_name,
            os.O_WRONLY | os.O_CREAT | os.O_EXCL,
            mode=0o600,
        )
        try:
            output = os.fdopen(descriptor, "w", encoding="utf-8")
            descriptor = -1
            with output:
                output.write(recording.model_dump_json())
                output.flush()
                os.fsync(output.fileno())
            os.replace(
                temporary_name,
                paths.manifest.name,
                src_dir_fd=self._directory,
                dst_dir_fd=self._directory,
            )
            self._sync()
        finally:
            if descriptor >= 0:
                os.close(descriptor)
            with contextlib.suppress(FileNotFoundError):
                os.unlink(temporary_name, dir_fd=self._directory)

    def list_saved(self) -> list[RecordingSnapshot]:
        recordings: list[RecordingSnapshot] = []
        for manifest_name in sorted(self._entry_names(suffix=".json"), reverse=True):
            if len(recordings) >= MAX_LISTED_RECORDINGS:
                break
            with contextlib.suppress(*UNREADABLE):
                recordings.append(self._read_manifest(manifest_name.removesuffix(".json")))
        return recordings

    def open_file(self, recording_id: str) -> OpenedRecording:
        paths = self.paths(recording_id)
        try:
            descriptor = self._open(paths.wav.name, os.O_RDONLY)
            file_stat = os.fstat(descriptor)
        except OSError as exc:
            raise RecordingError("not-found", "Recording not found. Refresh the recording list.") from exc
        return OpenedRecording(paths.wav.name, file_stat.st_size, os.fdopen(descriptor, "rb"))

    def ensure_file(self, recording_id: str) -> None:
        opened = self.open_file(recording_id)
        opened.source.close()

    def delete(self, recording_id: str) -> None:
        paths = self.paths(recording_id)
        try:
            self._regular_stat(paths.wav.name)
            os.unlink(paths.wav.name, dir_fd=self._directory)
        except OSError as exc:
            raise RecordingError("not-found", "Recording not found. Refresh the recording list.") from exc
        with contextlib.suppress(FileNotFoundError):
            os.unlink(paths.manifest.name, dir_fd=self._directory)
        self._sync()

    def recover(self) -> None:
        """Publish what a stopped bridge left unfinished, and describe every WAV that no manifest describes."""
        for part_name in self._entry_names(prefix=".", suffix=".wav.part"):
            with contextlib.suppress(*UNREADABLE):
                self._publish_unfinished(self.paths(part_name.removeprefix(".").removesuffix(".wav.part")))
        for wav_name in self._entry_names(suffix=".wav"):
            with contextlib.suppress(*UNREADABLE):
                self._restore_manifest(wav_name.removesuffix(".wav"))

    def _publish_unfinished(self, paths: RecordingPaths) -> None:
        with os.fdopen(self._open(paths.part.name, os.O_RDWR), "r+b") as output:
            data_bytes = complete_wav(output, self._format)
        if data_bytes:
            self.publish_part(paths)
        else:
            self.discard_part(paths)

    def _restore_manifest(self, recording_id: str) -> None:
        try:
            self._read_manifest(recording_id)
        except FileNotFoundError, ValueError:
            self.save_manifest(self._describe_wav(recording_id))

    def _read_manifest(self, recording_id: str) -> RecordingSnapshot:
        """Read what the manifest says about a recording, and check it against the WAV file."""
        paths = self.paths(recording_id)
        body = self._read_small_regular(paths.manifest.name, MAX_MANIFEST_BYTES)
        # Another version of the bridge may have written more fields.
        recording = RecordingSnapshot.model_validate_json(body, strict=True, extra="ignore")
        wav_bytes = self._regular_stat(paths.wav.name).st_size
        if (recording.id, recording.file_name, recording.bytes) != (
            recording_id,
            paths.wav.name,
            wav_bytes - WAV_HEADER.size,
        ) or recording.state not in {"complete", "interrupted"}:
            raise ValueError("the manifest does not describe its recording")
        return recording

    def _describe_wav(self, recording_id: str) -> RecordingSnapshot:
        """Build the manifest of a recording from its intact WAV file."""
        paths = self.paths(recording_id)
        with os.fdopen(self._open(paths.wav.name, os.O_RDONLY), "rb") as audio:
            details = os.fstat(audio.fileno())
            header = audio.read(WAV_HEADER.size)
        frames, rest = divmod(details.st_size - WAV_HEADER.size, self._format.frame_bytes)
        if frames <= 0 or rest or header != wav_header(frames * self._format.frame_bytes, self._format):
            raise ValueError("the WAV file is not a finished recording of this bridge")
        written = datetime.fromtimestamp(int(details.st_mtime), UTC)
        return RecordingSnapshot(
            id=recording_id,
            title=title_from_id(recording_id),
            source=RECOVERY_SOURCE_ID,
            state="interrupted",
            created_at=written,
            finished_at=written,
            frames=frames,
            bytes=frames * self._format.frame_bytes,
            duration_seconds=frames / self._format.rate,
            error="The details of this recording are lost, and it may end early. Check the audio before using it.",
            file_name=paths.wav.name,
        )

    def _open(self, name: str, flags: int, mode: int = 0o600) -> int:
        descriptor = os.open(
            name,
            flags | _os_flag("O_NOFOLLOW") | _os_flag("O_CLOEXEC"),
            mode,
            dir_fd=self._directory,
        )
        artifact = os.fstat(descriptor)
        if not stat.S_ISREG(artifact.st_mode) or artifact.st_nlink != 1:
            os.close(descriptor)
            raise OSError("recording artifact is not a private regular file")
        return descriptor

    def _regular_stat(self, name: str) -> os.stat_result:
        result = os.stat(name, dir_fd=self._directory, follow_symlinks=False)
        if not stat.S_ISREG(result.st_mode) or result.st_nlink != 1:
            raise OSError("recording artifact is not a private regular file")
        return result

    def _read_small_regular(self, name: str, maximum: int) -> bytes:
        descriptor = self._open(name, os.O_RDONLY)
        with os.fdopen(descriptor, "rb") as source:
            size = os.fstat(source.fileno()).st_size
            if size > maximum:
                raise ValueError("recording manifest is too large")
            return source.read(maximum + 1)

    def _entry_names(self, *, prefix: str = "", suffix: str) -> list[str]:
        names: list[str] = []
        flags = os.O_RDONLY | _os_flag("O_DIRECTORY") | _os_flag("O_NOFOLLOW") | _os_flag("O_CLOEXEC")
        directory = os.open(".", flags, dir_fd=self._directory)
        try:
            with os.scandir(directory) as entries:
                for index, entry in enumerate(entries):
                    if index >= MAX_STORE_SCAN_ENTRIES:
                        break
                    if (
                        entry.name.startswith(prefix)
                        and entry.name.endswith(suffix)
                        and entry.is_file(follow_symlinks=False)
                    ):
                        names.append(entry.name)
        finally:
            os.close(directory)
        return names

    def _sync(self) -> None:
        os.fsync(self._directory)


def _os_flag(name: str) -> int:
    return int(getattr(os, name, 0))
