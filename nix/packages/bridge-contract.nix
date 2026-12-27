{
  runCommand,
  python3,
  bridge,
}:

# The bridge API's OpenAPI document, from the models that serve it.
runCommand "streamline-bridge-contract"
  {
    nativeBuildInputs = [ (python3.withPackages (_: bridge.dependencies)) ];
    env.PYTHONPATH = "${../../bridge/src}";
  }
  ''
    mkdir $out
    python -m streamline_bridge.http.openapi $out/bridge-openapi.json
  ''
