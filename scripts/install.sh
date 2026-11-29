#!/usr/bin/env bash
# kveld -- a night-light daemon for Wayland and X11
#
# SPDX-License-Identifier: MIT
# Copyright © Josep Bigorra <jjbigorra@gmail.com>
#
# Install the daemon and the part it loads at run time: the (kveld config)
# settings language, the documents and the artwork.  A distribution recipe
# stages the same tree with --destdir, and a cross build names the binary it
# compiled with --binary.
set -euo pipefail
unset CDPATH

cd "$(dirname "${BASH_SOURCE[0]}")/.."
source_root=$PWD

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [--prefix DIR] [--destdir DIR] [--binary PATH]
                          [--no-build]

  --prefix DIR   install prefix (default: /usr/local)
  --destdir DIR  staging root, as used by package recipes (or $DESTDIR)
  --binary PATH  install this kveld instead of building one
  --no-build     install the target/release/kveld already built
EOF
}

prefix=/usr/local
destdir=${DESTDIR:-}
binary=
build=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prefix)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      prefix=$2
      shift 2
      ;;
    --prefix=*)
      prefix=${1#--prefix=}
      shift
      ;;
    --destdir)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      destdir=$2
      shift 2
      ;;
    --destdir=*)
      destdir=${1#--destdir=}
      shift
      ;;
    --binary)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      binary=$2
      build=0
      shift 2
      ;;
    --binary=*)
      binary=${1#--binary=}
      build=0
      shift
      ;;
    --no-build)
      build=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'install: unknown option %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -n "$binary" ]]; then
  [[ $binary = /* ]] || binary=$source_root/$binary
else
  if [[ $build -eq 1 ]]; then
    cargo build --locked --release --bin kveld
  fi
  binary=$source_root/target/release/kveld
fi

[[ -x "$binary" ]] || {
  printf 'install: %s is missing; run without --no-build first\n' "$binary" >&2
  exit 1
}

if [[ -n "$destdir" ]]; then
  root=$destdir${prefix}
else
  root=$prefix
fi

install -Dm755 "$binary" "$root/bin/kveld"
# The settings language is read on every reload of the schedule, so it travels
# with the binary and lands under the prefix the daemon already searches.
install -d "$root/share/guile/site/3.0"
cp -R "$source_root/scheme/kveld" "$root/share/guile/site/3.0/kveld"
install -Dm644 "$source_root/README.org" "$root/share/doc/kveld/README.org"
install -Dm644 "$source_root/NEWS.org" "$root/share/doc/kveld/NEWS.org"
# The artwork keeps its directory, because the README and the NEWS name the
# files relatively.
if [[ -d "$source_root/doc" ]]; then
  cp -R "$source_root/doc" "$root/share/doc/kveld/doc"
fi
install -Dm644 "$source_root/LICENSE" "$root/share/licenses/kveld/LICENSE"

printf 'installed kveld to %s/bin/kveld\n' "$root"
printf 'installed (kveld config) to %s\n' "$root/share/guile/site/3.0/kveld"
