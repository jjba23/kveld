;; kveld -- a night-light daemon for Wayland and X11
;;
;; SPDX-License-Identifier: MIT
;; Copyright © Josep Bigorra <jjbigorra@gmail.com>

;; The night light's own settings language.
;;
;; A daemon reads its own configuration; it does not ask a shell to evaluate one
;; for it.  A settings file is Scheme that imports this module and says how warm
;; the screen should be:
;;
;;   (use-modules (kveld config))
;;
;;   (kveld!
;;    #:enabled? #t
;;    #:mode 'scheduled
;;    #:temperature 3400
;;    #:start "19:00"
;;    #:end "07:00"
;;    #:transition 30)
;;
;; Every keyword has the same name and the same default the daemon has, so a key
;; a settings file omits keeps today's behaviour.  `#f` means "unset": the daemon
;; then uses its own default for that key.  A keyword this page does not know is
;; ignored rather than fatal, so one file can be read by two versions of kveld.
(define-module (kveld config)
  #:export (kveld!
            kveld-settings))

;; The settings this configuration describes, as the alist the Rust reader
;; decodes.  Before a file calls `(kveld!)` this is the daemon's own default: a
;; filter that is off, scheduled, at 3400 K between 19:00 and 07:00 with a
;; half-hour fade.
(define *settings*
  (list (cons 'enabled? #f)
        (cons 'mode 'scheduled)
        (cons 'temperature 3400)
        (cons 'start "19:00")
        (cons 'end "07:00")
        (cons 'transition 30)))

;; The entry point: what this configuration asks for.
;;
;;   enabled?     #t or #f; #f leaves the filter as the daemon starts it (off)
;;   mode         'scheduled follows `start` and `end`, 'always stays warm
;;   temperature  kelvin, 1000..6500; lower is warmer
;;   start        "HH:MM" when the fade begins (or minutes since midnight)
;;   end          "HH:MM" when the fade has finished (or minutes since midnight)
;;   transition   minutes the fade takes, 0..1440; both ends fade
;;
;; `#:enabled? #f` means "unset" as it does for every other key, and the daemon's
;; default is off as well, so a file that stays silent about it stays neutral
;; until the schedule says otherwise or `kveld --toggle` is asked.
(define* (kveld! #:key
                 (enabled? #f)
                 (mode 'scheduled)
                 (temperature 3400)
                 (start "19:00")
                 (end "07:00")
                 (transition 30)
                 #:allow-other-keys)
  (set! *settings*
        (list (cons 'enabled? enabled?)
              (cons 'mode mode)
              (cons 'temperature temperature)
              (cons 'start start)
              (cons 'end end)
              (cons 'transition transition)))
  *settings*)

;; What the Rust reader asks for.  A file that never calls `(kveld!)` gets the
;; daemon's own default rather than an error, which is what an empty settings
;; file means.
(define (kveld-settings)
  (or *settings* (kveld!)))
