#!/usr/bin/env bash
# Build redistributable packages for a Zedko POS desktop release.
#
# Usage: package-release.sh <binary> <version> <outdir> <target>
#
#   binary   path to the built binary (desktop or desktop.exe)
#   version  release version, e.g. 0.1.0
#   outdir   directory to write packages into
#   target   rust target triple, e.g. x86_64-unknown-linux-gnu
#
set -euo pipefail

binary="$1"
version="$2"
outdir="$3"
target="$4"

name="zedko-pos"
# Friendly OS label instead of the full Rust target triple.
case "$target" in
  *-linux-gnu)  distro="linux" ;;
  *-pc-windows-msvc) distro="windows" ;;
  *)            distro="$target" ;;
esac
base="${name}-${version}-${distro}"
desktop_file="apps/desktop/assets/${name}.desktop"
app_icon="apps/desktop/assets/${name}.png"
mkdir -p "$outdir"

if [[ "$target" == *-pc-windows-msvc ]]; then
    # Windows: ship the executable and README in a zip.
    root="${outdir}/${base}"
    rm -rf "$root"
    mkdir -p "$root"
    cp "$binary" "$root/zedko-pos.exe"
    cp README.md "$root/README.md"
    if command -v zip >/dev/null 2>&1; then
        (cd "$outdir" && zip -r "${base}.zip" "$base")
    else
        powershell.exe -NoProfile -Command \
            "Compress-Archive -Path '${outdir}\\${base}' -DestinationPath '${outdir}\\${base}.zip' -Force"
    fi
    rm -rf "$root"
    exit 0
fi

# Linux: tar.gz, .deb (Debian/Ubuntu) and .rpm (Fedora/RHEL).
root="${outdir}/${base}"
rm -rf "$root"
mkdir -p "$root/usr/bin" "$root/usr/share/doc/${name}" \
    "$root/usr/share/applications" "$root/usr/share/icons/hicolor/512x512/apps"
install -m 0755 "$binary" "$root/usr/bin/${name}"
cp README.md "$root/usr/share/doc/${name}/README.md"
cp "$desktop_file" "$root/usr/share/applications/${name}.desktop"
cp "$app_icon" "$root/usr/share/icons/hicolor/512x512/apps/${name}.png"

# Source tarball.
(cd "$outdir" && tar -czf "${base}.tar.gz" "$base")
rm -rf "$root"

# Debian package.
debroot="${outdir}/${base}-deb"
rm -rf "$debroot"
mkdir -p "$debroot/DEBIAN" "$debroot/usr/bin" "$debroot/usr/share/doc/${name}" \
    "$debroot/usr/share/applications" "$debroot/usr/share/icons/hicolor/512x512/apps"
cat > "$debroot/DEBIAN/control" <<EOF
Package: ${name}
Version: ${version}
Section: utils
Priority: optional
Architecture: amd64
Depends: libc6 (>= 2.35), libgcc-s1
Maintainer: Zedko POS <packaging@zedko.example>
Description: Zedko point-of-sale desktop till
 Zedko POS is a local-first point-of-sale till for retail shops.
EOF
install -m 0755 "$binary" "$debroot/usr/bin/${name}"
cp README.md "$debroot/usr/share/doc/${name}/README.md"
cp "$desktop_file" "$debroot/usr/share/applications/${name}.desktop"
cp "$app_icon" "$debroot/usr/share/icons/hicolor/512x512/apps/${name}.png"
dpkg-deb --root-owner-group --build "$debroot" "${outdir}/${base}.deb" >/dev/null
rm -rf "$debroot"

# Fedora / Red Hat package.
if command -v rpmbuild >/dev/null 2>&1; then
    # rpmbuild changes directory into BUILD, so a relative _topdir would make
    # %{SOURCE0} point at the wrong place. Keep it absolute.
    topdir="$(cd "$outdir" && pwd)/rpmbuild-${target}"
    rm -rf "$topdir"
    mkdir -p "$topdir"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
    cp "$binary" "$topdir/SOURCES/${name}"
    cp "$desktop_file" "$topdir/SOURCES/${name}.desktop"
    cp "$app_icon" "$topdir/SOURCES/${name}.png"
    cat > "$topdir/SPECS/${name}.spec" <<EOF
Name:           ${name}
Version:        ${version}
Release:        1%{?dist}
Summary:        Zedko point-of-sale desktop till
License:        Proprietary
BuildArch:      x86_64
Source0:        ${name}
Source1:        ${name}.desktop
Source2:        ${name}.png
Requires:       glibc >= 2.35

%description
Zedko POS is a local-first point-of-sale till for retail shops.

%install
mkdir -p %{buildroot}/usr/bin %{buildroot}/usr/share/applications \
    %{buildroot}/usr/share/icons/hicolor/512x512/apps
install -m 0755 %{SOURCE0} %{buildroot}/usr/bin/${name}
install -m 0644 %{SOURCE1} %{buildroot}/usr/share/applications/${name}.desktop
install -m 0644 %{SOURCE2} %{buildroot}/usr/share/icons/hicolor/512x512/apps/${name}.png

%files
/usr/bin/${name}
/usr/share/applications/${name}.desktop
/usr/share/icons/hicolor/512x512/apps/${name}.png

%changelog
* $(date '+%a %b %d %Y') Zedko POS <packaging@zedko.example> - ${version}-1
- Initial release
EOF
    rpmbuild -bb --define "_topdir $topdir" "$topdir/SPECS/${name}.spec" >/dev/null
    cp "$topdir/RPMS/x86_64"/*.rpm "${outdir}/${base}.rpm"
    rm -rf "$topdir"
fi
