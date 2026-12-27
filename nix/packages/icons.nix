{ runCommand, resvg }:

# The icon as Home Assistant shows it, from the one drawing (docs/icon.md).
runCommand "streamline-icons" { nativeBuildInputs = [ resvg ]; } ''
  mkdir $out
  resvg --width 128 --height 128 ${../../web/src/icon.svg} $out/icon.png
  resvg --width 250 --height 250 ${../../web/src/icon.svg} $out/logo.png
''
