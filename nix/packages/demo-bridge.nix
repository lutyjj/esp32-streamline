{
  writeShellApplication,
  python3,
  bridge,
}:

# A bridge to look at: it starts empty, on this computer only, and a source streams the
# firmware's conformance frames into it. No Sendspin server answers, so publishing to
# Music Assistant stays connecting while pairing tokens still work.
writeShellApplication {
  name = "demo-bridge";
  runtimeInputs = [
    bridge
    python3
  ];
  text = ''
    state=$(mktemp --directory)
    python3 ${../../tools/src/streamline_tools/pcm_source.py} ${../../docs/pcm-frame-vectors.json} 127.0.0.1 &
    trap 'kill %1; rm --recursive "$state"' EXIT
    export STREAMLINE_API_TOKEN="''${STREAMLINE_API_TOKEN:-streamline-demo-bridge-token}"
    streamline-bridge \
      --http-bind 127.0.0.1 \
      --tcp-bind 127.0.0.1 \
      --transport-state-file "$state/transport.json" \
      --recordings-dir "$state/recordings" \
      --sendspin-server-url ws://127.0.0.1:9/sendspin \
      --sendspin-state-dir "$state/sendspin"
  '';
  meta.description = "Run a bridge with a source that streams to it";
}
