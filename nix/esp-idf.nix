{
  lib,
  stdenv,
  fetchFromGitHub,
  fetchPypi,
  fetchurl,
  fetchzip,
  autoPatchelfHook,
  SDL2,
  cmake,
  esptool,
  libgcrypt,
  libslirp,
  libxml2_13,
  ninja,
  pixman,
  python3,
  zlib,
}:

# ESP-IDF. A build that has it and its `tools` among its inputs, and its path in `IDF_PATH`,
# runs in an activated ESP-IDF.
let
  version = "6.1.1";

  # What Espressif releases it with. Fetched during evaluation, which reads the address and the
  # hash of each tool from it.
  inherit
    (lib.importJSON (
      builtins.fetchurl {
        url = "https://raw.githubusercontent.com/espressif/esp-idf/v${version}/tools/tools.json";
        sha256 = "11kv2sy8bqlcjwpgm8yva514vlsww27hrk7k70wfbcil9cvnjhma";
      }
    ))
    tools
    ;

  platforms = {
    aarch64-linux = "linux-arm64";
    x86_64-linux = "linux-amd64";
  };

  espressifTool =
    name:
    let
      release =
        lib.findFirst (release: release.status == "recommended") null
          (lib.findFirst (tool: tool.name == name) null tools).versions;
    in
    stdenv.mkDerivation {
      pname = name;
      version = release.name;
      src = fetchurl {
        inherit (release.${platforms.${stdenv.hostPlatform.system}}) url sha256;
      };
      nativeBuildInputs = [ autoPatchelfHook ];
      buildInputs = [
        SDL2
        libgcrypt
        libslirp
        libxml2_13
        pixman
        stdenv.cc.cc.lib
        zlib
      ];
      installPhase = "cp -r . $out";
      dontStrip = true;
    };

  esp-idf-kconfig = python3.pkgs.buildPythonPackage rec {
    pname = "esp-idf-kconfig";
    version = "3.15.0";
    pyproject = true;
    src = fetchPypi {
      pname = "esp_idf_kconfig";
      inherit version;
      hash = "sha256-Dzq5hM1A4dD3Ek3OtIePcOdB/BOAUfYBW2leK8FT5V4=";
    };
    build-system = [ python3.pkgs.setuptools ];
    dependencies = with python3.pkgs; [
      esp-pylib
      pyparsing
      textual
    ];
  };

  # What the device program uses of the component registry. The names are those that
  # Espressif's component manager gives them.
  components = {
    espressif__mdns = fetchzip {
      url = "https://components-file.espressif.com/components/espressif/mdns/1.15.0/espressif__mdns-v1.15.0.zip";
      hash = "sha256-j4K300Qqpc4nTfOFHgcD7X1lUc77ixtz0S7e1bdio60=";
      stripRoot = false;
    };
    espressif__dp83848 = fetchzip {
      url = "https://components-file.espressif.com/components/espressif/dp83848/1.1.0/espressif__dp83848-v1.1.0.zip";
      hash = "sha256-BJTri02juvVP31ektHQ9nOAnnB8JAgE9kVi3Ln/9WzU=";
      stripRoot = false;
    };
  };
in
stdenv.mkDerivation {
  pname = "esp-idf";
  inherit version;
  src = fetchFromGitHub {
    owner = "espressif";
    repo = "esp-idf";
    tag = "v${version}";
    fetchSubmodules = true;
    hash = "sha256-TpTA8UIAo3aWSkRosozrOepQF6lka2x5/z8NfnHF8Rc=";
  };

  # The packages come from nixpkgs, not from the environment that ESP-IDF installs.
  postPatch = ''
    substituteInPlace tools/cmake/build.cmake \
      --replace-fail "__CHECK_PYTHON 1" "__CHECK_PYTHON 0"
    patchShebangs --build tools/idf.py
  '';

  dontConfigure = true;
  dontBuild = true;
  installPhase = ''
    runHook preInstall
    cp -r . $out
    ${lib.concatStrings (
      lib.mapAttrsToList (name: source: "ln -s ${source} $out/components/${name}\n") components
    )}
    mkdir $out/bin
    ln -s ../tools/idf.py $out/bin
    runHook postInstall
  '';
  dontFixup = true;

  passthru = rec {
    # Reads the headers for the Rust bindings.
    libclang = espressifTool "esp-clang-libs";
    # Emulates the device.
    qemu = espressifTool "qemu-xtensa";
    # Runs ESP-IDF's scripts, and has esptool and espsecure.
    python = python3.withPackages (packages: [
      (packages.toPythonModule esptool)
      esp-idf-kconfig
      packages.packaging
      packages.pyelftools
      packages.pyparsing
    ]);
    tools = [
      cmake
      (espressifTool "xtensa-esp-elf")
      ninja
      python
    ];
  };
  meta.platforms = lib.attrNames platforms;
}
