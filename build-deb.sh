#!/bin/sh
# Builds dist/pixelcommander_<version>_amd64.deb from target/release/pixelcommander.
# Build the binary first (CI: OPENSSL_STATIC=1 cargo build --release on an older Ubuntu for wide compatibility).
set -e
umask 022
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
PKG=pixelcommander
BIN=target/release/pixelcommander
[ -x "$BIN" ] || cargo build --release
BUILD=$(mktemp -d); ROOT="$BUILD/root"; trap 'rm -rf "$BUILD"' EXIT
install -Dm 0755 "$BIN" "$ROOT/usr/bin/pixelcommander"
strip "$ROOT/usr/bin/pixelcommander"
install -Dm 0644 packaging/pixelcommander.desktop "$ROOT/usr/share/applications/pixelcommander.desktop"
install -Dm 0644 assets/pixelcommander.png "$ROOT/usr/share/pixmaps/pixelcommander.png"
install -Dm 0644 README.md "$ROOT/usr/share/doc/$PKG/README.md"
printf 'Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\nUpstream-Name: PixelCommander\nFiles: *\nLicense: MIT\n' > "$ROOT/usr/share/doc/$PKG/copyright"
# shared libraries the binary links against (dpkg-shlibdeps when available)
LIBDEPS=""
if command -v dpkg-shlibdeps >/dev/null 2>&1; then
    mkdir -p "$BUILD/s/debian"; printf 'Source: %s\n\nPackage: %s\nArchitecture: amd64\n' $PKG $PKG > "$BUILD/s/debian/control"
    LIBDEPS=$(cd "$BUILD/s" && dpkg-shlibdeps -O "$ROOT/usr/bin/pixelcommander" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
fi
DEPENDS="${LIBDEPS:+$LIBDEPS, }libx11-6, libxcursor1, libxrandr2, libxi6, libxkbcommon0, libxkbcommon-x11-0"
mkdir -p "$ROOT/DEBIAN"
cat > "$ROOT/DEBIAN/control" <<CTRL
Package: $PKG
Version: $VERSION
Section: utils
Priority: optional
Architecture: amd64
Installed-Size: $(du -sk "$ROOT/usr" | cut -f1)
Depends: $DEPENDS
Recommends: xdg-utils
Suggests: 7zip | p7zip-full, unrar
Maintainer: Random Pixel Studios <noreply@github.com>
Homepage: https://github.com/RandomPixelStudios/PixelCommander
Description: Two-panel file manager in the style of Total Commander
 PixelCommander is an orthodox two-panel file manager written in Rust:
 tabs, function key bar, internal viewer and editor, archive browsing
 (zip/tar/7z/rar), file search, multi-rename, folder compare and sync,
 checksums, file splitting and FTP/SFTP connections.
CTRL
(cd "$ROOT" && find usr -type f -exec md5sum {} + > DEBIAN/md5sums)
mkdir -p dist
OUT="dist/${PKG}_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group --build "$ROOT" "$OUT"
echo "Built: $OUT"
