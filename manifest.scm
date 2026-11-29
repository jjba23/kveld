;; kveld -- a night-light daemon for Wayland and X11
;;
;; SPDX-License-Identifier: MIT

(use-modules (guix packages)
             (gnu)
             (gnu packages)
             (gnu packages gtk)
             (gnu packages guile)
             (gnu packages pkg-config)
             (gnu packages rust)
             (gnu packages xorg)
             (gnu packages commencement))

(packages->manifest
 (list (list rust "out")
       (list rust "cargo")
       (list rust "tools")
       (list rust "rust-src")
       gcc-toolchain
       pkg-config
       gtk
       guile
       wayland
       libxcb
       coreutils
       util-linux))
