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
Version:        0.3.0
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
Requires:       gtk4
Requires:       guile
Requires:       hicolor-icon-theme
Requires:       libxcb1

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
cd %{name}-%{version}

# `cargo build' fetches crates.io, which an OBS build cannot reach: vendor the
# registry (the cargo_vendor service, or cargo vendor plus a .cargo/config.toml
# source replacement) and add --offline to this command and to %check.
cargo build --release --locked --bin kveld

%check
cd %{name}-%{version}

cargo test --locked

%install
cd %{name}-%{version}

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
* Sun Nov 29 2026 Josep Bigorra <jjbigorra@gmail.com> - 0.3.0
- Initial package: the daemon and the (kveld config) settings language, staged
  by scripts/install.sh
