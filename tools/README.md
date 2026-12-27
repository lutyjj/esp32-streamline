# Tools

Programs for developers of this repository. Nothing here ships to users or runs on the
device.

```sh
nix shell .#tools --command streamline-analyze --reference song.flac --capture capture.wav
```

- `streamline-analyze` compares a [recording of the stream](../docs/recordings.md) with the
  original audio. It finds the offset between them, then reports levels, the balance and
  mapping of the channels, and the difference in frequency response. A reference is any
  file that FFmpeg reads.
- `streamline-pcm-source` streams the firmware's conformance frames
  (`docs/pcm-frame-vectors.json`) to a bridge in real time and connects again when the
  bridge drops it. The demo bridge and the test of the container images run it as their
  source.

A new tool is a module in `src/streamline_tools` with an entry point in `pyproject.toml`.
