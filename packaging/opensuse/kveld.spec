#
# spec file for package kveld
#
# Copyright (c) 2026 SUSE LLC and contributors
#
# All modifications and additions to the file contributed by third parties
# remain the property of their copyright owners, unless otherwise agreed
# upon. The license for this file, and modifications and additions to the
# file, is the same license as for the pristine package itself (unless the
# license for the pristine package is not an Open Source License, in which
# case the license is the MIT License). An "Open Source License" is a
# license that conforms to the Open Source Definition (Version 1.9)
# published by the Open Source Initiative.

# Please submit bugfixes or comments via http://bugs.opensuse.org/
#

Name:           kveld
Version:        0.4.1
Release:        0
Summary:        Night-light daemon for Wayland and X11, configured in GNU Guile Scheme
License:        MIT
URL:            https://github.com/jjba23/kveld
Source0:        %{name}-%{version}.tar.gz
BuildRequires:  cargo
BuildRequires:  gcc
BuildRequires:  pkgconfig
BuildRequires:  pkgconfig(glib-2.0)
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(guile-3.0)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xcb)
BuildRequires:  rust
# The shared libraries are rpm's to name: its ELF dependency generator
# writes the soname requires, and the package that provides one is called
# libgtk-4-1 on openSUSE and gtk4 on Fedora.  The two here are the
# runtime pieces that carry no soname.
Requires:       guile
Requires:       hicolor-icon-theme

%description
kveld warms the screen on a schedule: it adjusts the display's gamma through
wlr-gamma-control on Wayland and through RandR on X11, fades in and out at the
ends of the schedule, and restores the original gamma table when it exits.

The schedule, the colour temperature and the transition are described in a GNU
Guile Scheme settings file that kveld evaluates itself with libguile, and a
running daemon can be flipped with "kveld --toggle" over a per-user control
socket.  It is a daemon of its own: no shell, no session manager and no D-Bus
name are involved.

%prep
%autosetup

%build
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# `cargo build' fetches crates.io, which an OBS build cannot reach: vendor the
# registry (the cargo_vendor service, or cargo vendor plus a .cargo/config.toml
# source replacement) and add --offline to this command and to %check.
cargo build --release --locked --bin kveld

%check
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# The tests find the source tree's scheme/ through the debug build's
# manifest directory; spell the path out for Guile as well, so the check
# does not depend on which profile the test binary was built with.
export GUILE_LOAD_PATH="$PWD/scheme${GUILE_LOAD_PATH:+:$GUILE_LOAD_PATH}"
cargo test --locked

%install
# rpm 4.20 and later extract into a per-package build directory and leave
# the working directory there; older versions leave it one level above.
[ -d %{name}-%{version} ] && cd %{name}-%{version} || true

# One installer for every recipe: scripts/install.sh stages the binary, the
# (kveld config) settings language, the documents, the artwork and the licence.
scripts/install.sh --prefix /usr --destdir %{buildroot} --no-build

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%{_datadir}/doc/%{name}
%{_bindir}/kveld
%dir %{_datadir}/guile
%dir %{_datadir}/guile/site
%dir %{_datadir}/guile/site/3.0
%{_datadir}/guile/site/3.0/kveld

%changelog
* Mon Dec 07 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.4.1
- Pin Guix master.
* Mon Dec 07 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.4.0
- Add runtime status, enable/disable, temperature, and mode verbs to the control socket and CLI
* Wed Dec 02 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.7
- Builds against Guix master at ecbebf72; nothing else changed.
* Mon Nov 30 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.6
- The release logic is one ritual, the same in every project: `maak release' writes the copies, the notes, the commit, the tag, the push and the release on the forge.
* Mon Nov 30 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.5
- Continuous integration: every pull request now runs the suite on Byggsteg

* Mon Nov 30 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.4
- Every badge in badges/ is the crystal-glass set of ggg 2.4.0
* Sun Nov 29 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.3
- New upstream release: the container harness builds and installs the package
  on Void Linux with xbps-src, and checks the Debian package harder
* Sun Nov 29 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.2
- New upstream release: the packaging fixes the container runs turned up
- Find the source directory on rpm 4.20 and later, and give %check the source
  tree's scheme/ directory
- Name no libraries here: rpm's ELF generator writes the soname requires
* Sun Nov 29 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.1
- New upstream release: packaging for six distributions
- packaging/ carries the debhelper source package, the xbps-src template, the
  PKGBUILD and this spec, and all four stage the tree scripts/install.sh
  produces
- scripts/distro-build.sh builds each recipe in its distribution's container
* Sun Nov 29 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.0
- Initial package: the daemon and the (kveld config) settings language, staged
  by scripts/install.sh
