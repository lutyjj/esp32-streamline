{ runCommand, gitleaks }:

# No file that git tracks holds a secret.
runCommand "streamline-secrets" { nativeBuildInputs = [ gitleaks ]; } ''
  gitleaks dir --no-banner --redact --verbose ${../..}
  touch $out
''
