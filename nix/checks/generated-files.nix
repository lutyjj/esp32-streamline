{
  runCommand,
  contract,
  bridge-contract,
  icons,
}:

# The files of this repository that a build writes are as the build writes them now.
runCommand "streamline-generated-files" { } ''
  compare() {
    if ! cmp "$1" "$2/$(basename "$1")"; then
      echo "Run: nix run .#generate" >&2
      exit 1
    fi
  }
  for file in ${contract}/* ${bridge-contract}/*; do
    compare "$file" ${../../docs}
  done
  for file in ${icons}/*; do
    compare "$file" ${../../ha-addon}
  done
  touch $out
''
