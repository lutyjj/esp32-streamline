{ runCommand, contract }:

# docs/ holds the contract as the core generates it.
runCommand "committed-contract" { } ''
  for file in ${contract}/*; do
    if ! cmp "$file" "${../../docs}/$(basename "$file")"; then
      echo "docs/$(basename "$file") is stale; run: nix run .#generate" >&2
      exit 1
    fi
  done
  touch $out
''
