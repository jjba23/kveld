;; kveld -- a night-light daemon for Wayland and X11
;;
;; SPDX-License-Identifier: MIT
;; Copyright © Josep Bigorra <jjbigorra@gmail.com>

(use-modules (guix packages)
             (guix gexp)
             (guix git-download)
             (guix import crate)
             (guix build-system cargo)
             ((guix licenses)
              #:prefix license:)
             (gnu packages guile)
             (gnu packages gtk)
             (gnu packages pkg-config)
             (gnu packages xorg))

(define %source-dir
  (dirname (current-filename)))

(define-public kveld
  (package
    (name "kveld")
    (version "0.3.3")
    (source
     (local-file %source-dir
                 #:recursive? #t
                 #:select? (git-predicate %source-dir)))
    (build-system cargo-build-system)
    (arguments
     '(#:cargo-package-crates '()
       #:install-source? #f
       #:tests? #t
       #:phases
       (modify-phases %standard-phases
         (replace 'check
           (lambda* (#:key tests? #:allow-other-keys)
             (when tests?
               (setenv "HOME" (getcwd))
               (setenv "XDG_RUNTIME_DIR" (getcwd))
               (invoke "cargo" "test" "--locked"))))
         (replace 'install
           (lambda* (#:key outputs #:allow-other-keys)
             (let ((out (assoc-ref outputs "out")))
               (install-file "target/release/kveld"
                             (string-append out "/bin"))
               (copy-recursively "scheme/kveld"
                                 (string-append out
                                                "/share/guile/site/3.0/kveld"))
               (install-file "README.org"
                             (string-append out "/share/doc/kveld"))
               (install-file "NEWS.org"
                             (string-append out "/share/doc/kveld"))
               (when (file-exists? "doc")
                 (copy-recursively "doc"
                                   (string-append out "/share/doc/kveld/doc")))
               (install-file "LICENSE"
                             (string-append out "/share/licenses/kveld"))))))))
    (native-inputs (list pkg-config))
    (inputs
     (append
      (cargo-inputs-from-lockfile "Cargo.lock")
      (list gtk guile libxcb)))
    (home-page "https://github.com/jjba23/kveld")
    (synopsis "Night-light daemon for Wayland and X11")
    (description
     "Kveld warms the screen on a schedule.  It uses the compositor's
wlr-gamma-control protocol on Wayland and RandR on X11, fades both ends of the
schedule, and restores the original gamma table when it exits.  It reads its own
Scheme settings file with libguile, so it is configured by `(kveld config)` in
$XDG_CONFIG_HOME/kveld/settings.scm rather than by a shell, and a running daemon
can be flipped with `kveld --toggle` over a per-user control socket.")
    (license license:expat)))

kveld
