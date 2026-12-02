# kveld -- a night-light daemon for Wayland and X11
#
# SPDX-License-Identifier: MIT
# Copyright © Josep Bigorra <jjbigorra@gmail.com>

{
  lib,
  rustPlatform,
  pkg-config,
  gtk4,
  guile,
  wayland,
  libxcb,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "kveld";
  version = "0.3.7";

  src = lib.cleanSourceWith {
    src = ./.;
    filter =
      path: type:
      let
        base = baseNameOf (toString path);
      in
      !(builtins.elem (toString path) [ (toString ./target) ])
      && !(builtins.elem base [ "result" "dist" ".direnv" ])
      && lib.cleanSourceFilter path type;
  };

  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ pkg-config ];
  buildInputs = [
    gtk4
    guile
    wayland
    libxcb
  ];

  doCheck = true;

  checkPhase = ''
    runHook preCheck
    export HOME=$TMPDIR
    export XDG_RUNTIME_DIR=$TMPDIR
    cargo test --locked
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall

    install -Dm755 target/release/kveld $out/bin/kveld
    install -d $out/share/guile/site/3.0
    cp -R scheme/kveld $out/share/guile/site/3.0/kveld
    install -Dm644 README.org $out/share/doc/kveld/README.org
    install -Dm644 NEWS.org $out/share/doc/kveld/NEWS.org
    if [ -d doc ]; then cp -R doc $out/share/doc/kveld/doc; fi
    install -Dm644 LICENSE $out/share/licenses/kveld/LICENSE

    runHook postInstall
  '';

  meta = with lib; {
    description = "A night-light daemon for Wayland and X11, configured by its own Scheme file";
    homepage = "https://github.com/jjba23/kveld";
    license = licenses.mit;
    platforms = platforms.linux;
  };
})
