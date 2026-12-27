{
  runCommand,
  contract,
  bridge-contract,
}:

# docs/ holds the contracts as the core and the bridge generate them.
runCommand "committed-contract" { } ''
  for file in ${contract}/* ${bridge-contract}/*; do
    if ! cmp "$file" "${../../docs}/$(basename "$file")"; then
      echo "docs/$(basename "$file") is stale; run: nix run .#generate" >&2
      exit 1
    fi
  done
  touch $out
''
