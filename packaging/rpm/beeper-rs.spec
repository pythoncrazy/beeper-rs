%global debug_package %{nil}
%global crate beeper-rs

# The binary is a self-contained Rust build; it links only against the base
# system libraries (glibc, alsa-lib, wayland, libxkbcommon, libX11), so the
# package declares no extra runtime Requires.
#
# Two build modes:
#   default            builds from the source tarball with cargo (reproducible;
#                      what CI and a distribution build use).
#   --with prebuilt    skips the cargo build and installs the binary the build
#                      script already produced, given via --define _beeper_rs_bin
#                      (fast local iteration). Off by default, so a plain
#                      `rpmbuild -bb` builds from source.
%bcond_with prebuilt

Name:           beeper-rs
Version:        4.3.462
Release:        1%{?dist}
Summary:        Unofficial native Rust client and server for the Beeper Desktop API

License:        MIT
URL:            https://github.com/EmissaryMD/Rusty-Beeper
# Source tarball produced by `packaging/build.sh` (a copy of the working tree).
Source0:        %{crate}-%{version}.tar.gz

# The icon is Beeper's trademarked logo, kept for interoperability (see NOTICE).
# It is installed under the project's own name so it never implies affiliation.
Source1:        beeper-rs.svg

BuildRequires:  cargo
BuildRequires:  pkgconfig(alsa)
BuildRequires:  pkgconfig(libxkbcommon)

%description
beeper-rs is an unofficial, independent Rust client and server that speaks the
Beeper Desktop API (OAuth 2.1 + PKCE, the Matrix client, and the local control
protocol). It is not affiliated with Beeper Inc. or Automattic Inc.

The package installs the GUI binary, the headless `serve` mode, a desktop entry,
and the trademark notice. Data is kept in an isolated folder and is never written
to the Beeper Desktop folder.

%prep
%setup -q

%build
%if !%{with prebuilt}
cargo build --release --locked
%endif

%install
mkdir -p %{buildroot}%{_bindir}
mkdir -p %{buildroot}%{_datadir}/applications
mkdir -p %{buildroot}%{_datadir}/icons/hicolor/scalable/apps
mkdir -p %{buildroot}%{_defaultdocdir}/%{name}

%if %{with prebuilt}
install -m 0755 "%{_beeper_rs_bin}" %{buildroot}%{_bindir}/%{name}
%else
install -m 0755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
%endif

install -m 0644 %{SOURCE1} %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

# The desktop entry is the shared canonical file from the source tree.
install -m 0644 packaging/%{name}.desktop %{buildroot}%{_datadir}/applications/%{name}.desktop

# Ship the license, trademark notice, and the testing changelog with the package.
# They are installed to the package doc directory; %files lists them by their
# buildroot-relative path so the %doc/%license macros resolve.
for doc in LICENSE NOTICE CHANGELOG-TESTING.md; do
    [ -f "$doc" ] && install -m 0644 "$doc" %{buildroot}%{_defaultdocdir}/%{name}/
done

%files
%license %{_defaultdocdir}/%{name}/LICENSE
%doc %{_defaultdocdir}/%{name}/NOTICE
%doc %{_defaultdocdir}/%{name}/CHANGELOG-TESTING.md
%{_bindir}/%{name}
%{_datadir}/applications/%{name}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

%changelog
* Thu Dec 31 2026 beeper-rs maintainers - 4.3.462-1
- Initial RPM packaging for the testing variant (slice 3c).
