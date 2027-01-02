#!/usr/bin/env bash
# packaging/build.sh — build the installable packages of the testing variant.
#
# Produces, in dist/:
#   beeper-rs-<version>-<version>.tar.gz  the source tarball the RPM is built from
#   beeper-rs-<version>.rpm               the RPM (built from the tarball)
#   beeper-rs_<version>_amd64.deb         the DEB
#
# The binary is built once with cargo and reused by the RPM (via the spec's
# `--with prebuilt` path) and the DEB, so a local run does not invoke cargo
# inside rpmbuild. CI and a distribution build can instead run the spec in its
# default source mode (cargo inside rpmbuild) for a fully reproducible RPM.
#
# Usage: packaging/build.sh [rpm|deb|all]   (default: all)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/.." && pwd)"
# The root [package] uses `version.workspace = true`; the real version lives in
# [workspace.package]. Take the first concrete `version = "..."` in the file.
version="$(sed -n 's/^version *= *"\(.*\)".*/\1/p' "$repo/Cargo.toml" | head -1)"
[ -n "$version" ] || { echo "build.sh: could not determine the version" >&2; exit 1; }

target="${1:-all}"
dist="$repo/dist"
mkdir -p "$dist"

icon_src="$repo/crates/beeper-ui/assets/beeper.svg"
[ -f "$icon_src" ] || { echo "build.sh: icon not found at $icon_src" >&2; exit 1; }

# --- build the binary once ---------------------------------------------------
# BEEPER_RS_BIN lets a caller point the packaging at an already-built binary
# (useful for testing the packaging without a full build); otherwise the
# release binary is built on demand.
binary_path() {
    if [ -n "${BEEPER_RS_BIN:-}" ]; then
        printf '%s' "$BEEPER_RS_BIN"
    else
        printf '%s' "$repo/target/release/beeper-rs"
    fi
}

build_binary() {
    local bin
    bin="$(binary_path)"
    if [ -n "${BEEPER_RS_BIN:-}" ]; then
        echo "==> using BEEPER_RS_BIN=$bin"
    elif [ ! -x "$bin" ]; then
        echo "==> cargo build --release --locked"
        (cd "$repo" && cargo build --release --locked)
    else
        echo "==> reusing $bin"
    fi
}

# --- the source tarball the RPM is built from -------------------------------
# A copy of the working tree under a single top-level directory, excluding the
# build artifacts. This is what `rpmbuild` unpacks in %prep.
make_tarball() {
    local tarball="$dist/beeper-rs-${version}.tar.gz"
    local stage
    stage="$(mktemp -d)"
    mkdir -p "$stage/beeper-rs-${version}"
    tar -cf - -C "$repo" --exclude=./target --exclude=./.git --exclude=./dist . \
        | tar -xf - -C "$stage/beeper-rs-${version}"
    tar -czf "$tarball" -C "$stage" "beeper-rs-${version}"
    rm -rf "$stage"
    echo "==> source tarball: $tarball"
}

# --- RPM ---------------------------------------------------------------------
build_rpm() {
    build_binary
    make_tarball
    local topdir
    topdir="$(mktemp -d)"
    mkdir -p "$topdir/SOURCES" "$topdir/BUILD" "$topdir/RPMS" "$topdir/SPECS"
    cp "$dist/beeper-rs-${version}.tar.gz" "$topdir/SOURCES/"
    cp "$icon_src" "$topdir/SOURCES/beeper-rs.svg"
    cp "$repo/packaging/rpm/beeper-rs.spec" "$topdir/SPECS/"
    echo "==> rpmbuild (prebuilt binary)"
    # --nodeps: the BuildRequires describe a proper RPM build environment; this
    # build uses cargo + system packages, so the RPM-db check is skipped.
    rpmbuild --nodeps --define "_topdir $topdir" --with prebuilt \
        --define "_beeper_rs_bin $(binary_path)" \
        -bb "$topdir/SPECS/beeper-rs.spec" >/dev/null
    # Collect the built RPM(s) into dist/.
    find "$topdir/RPMS" -name '*.rpm' -exec cp {} "$dist/" \;
    rm -rf "$topdir"
    echo "==> RPM: $(ls "$dist"/beeper-rs-${version}-*.rpm 2>/dev/null | tr '\n' ' ')"
}

# --- DEB ---------------------------------------------------------------------
build_deb() {
    build_binary
    local pkgroot
    pkgroot="$(mktemp -d)"
    mkdir -p "$pkgroot/DEBIAN"
    cp -r "$repo/packaging/deb/DEBIAN/." "$pkgroot/DEBIAN/"
    # The maintainer scripts must be executable.
    chmod 0755 "$pkgroot/DEBIAN/"* 2>/dev/null || true

    mkdir -p "$pkgroot/usr/bin"
    mkdir -p "$pkgroot/usr/share/applications"
    mkdir -p "$pkgroot/usr/share/icons/hicolor/scalable/apps"
    mkdir -p "$pkgroot/usr/share/doc/beeper-rs"

    install -m 0755 "$(binary_path)" "$pkgroot/usr/bin/beeper-rs"
    install -m 0644 "$repo/packaging/beeper-rs.desktop" "$pkgroot/usr/share/applications/beeper-rs.desktop"
    install -m 0644 "$icon_src" "$pkgroot/usr/share/icons/hicolor/scalable/apps/beeper-rs.svg"
    for doc in LICENSE NOTICE CHANGELOG-TESTING.md; do
        [ -f "$repo/$doc" ] && install -m 0644 "$repo/$doc" "$pkgroot/usr/share/doc/beeper-rs/"
    done

    echo "==> dpkg-deb --build"
    dpkg-deb --build --root-owner-group "$pkgroot" "$dist/beeper-rs_${version}_amd64.deb"
    rm -rf "$pkgroot"
    echo "==> DEB: $dist/beeper-rs_${version}_amd64.deb"
}

case "$target" in
    rpm) build_rpm ;;
    deb) build_deb ;;
    all) build_rpm; build_deb ;;
    *) echo "usage: $0 [rpm|deb|all]" >&2; exit 2 ;;
esac

echo "==> done; artifacts in $dist"
