# dusk -- a night-light daemon for Wayland and X11
#
# SPDX-License-Identifier: MIT
# Copyright © Josep Bigorra <jjbigorra@gmail.com>

{
  lib,
  rustPlatform,
  pkg-config,
  gtk4,
  wayland,
  libxcb,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "dusk";
  version = "0.1.0";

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
  buildInputs = [ gtk4 wayland libxcb ];

  doCheck = true;

  checkPhase = ''
    runHook preCheck
    export HOME=$TMPDIR
    export XDG_RUNTIME_DIR=$TMPDIR
    cargo test --locked
    runHook postCheck
  '';

  meta = with lib; {
    description = "A night-light daemon for Wayland and X11";
    homepage = "https://github.com/jjba23/dusk";
    license = licenses.mit;
    platforms = platforms.linux;
  };
})
