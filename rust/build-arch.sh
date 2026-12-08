#!/bin/sh
# Builds dist/pixelcommander-<version>-1-x86_64.pkg.tar.zst (Arch Linux, Rust version) without makepkg.
# Needs cargo, bsdtar and zstd.
set -e
umask 022
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
PKG=pixelcommander
cargo build --release
BUILD=$(mktemp -d); P="$BUILD/pkg"; trap 'rm -rf "$BUILD"' EXIT
install -Dm 0755 target/release/pixelcommander "$P/usr/bin/pixelcommander"
strip "$P/usr/bin/pixelcommander"
sed 's/;Qt;/;/' ../packaging/pixelcommander.desktop > "$BUILD/d"
install -Dm 0644 "$BUILD/d" "$P/usr/share/applications/pixelcommander.desktop"
install -Dm 0644 assets/pixelcommander.png "$P/usr/share/pixmaps/pixelcommander.png"
install -Dm 0644 ../LICENSE "$P/usr/share/licenses/$PKG/LICENSE"
install -Dm 0644 ../README.md "$P/usr/share/doc/$PKG/README.md"
cat > "$P/.PKGINFO" <<INFO
pkgname = $PKG
pkgbase = $PKG
pkgver = $VERSION-1
pkgdesc = Two-panel file manager in the style of Total Commander (Rust)
url = https://github.com/RandomPixelStudios/PixelCommander
builddate = $(date +%s)
packager = RandomPixelStudios
size = $(du -sb "$P/usr" | cut -f1)
arch = x86_64
license = MIT
depend = glibc
depend = gcc-libs
depend = openssl
depend = zlib
depend = zstd
depend = brotli
depend = libxkbcommon
depend = libxkbcommon-x11
depend = libx11
depend = libxcursor
depend = libxrandr
depend = libxi
optdepend = wayland: native Wayland support
optdepend = xdg-utils: open files with default applications
optdepend = 7zip: 7z archive support
optdepend = unrar: RAR archive support
INFO
mkdir -p ../dist
OUT="$(cd ..; pwd)/dist/$PKG-$VERSION-1-x86_64.pkg.tar.zst"
cd "$P"
LANG=C bsdtar -czf .MTREE --format=mtree --uid 0 --gid 0 --uname root --gname root \
    --options='!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link' .PKGINFO usr
LANG=C bsdtar -cf - --uid 0 --gid 0 --uname root --gname root .MTREE .PKGINFO usr | zstd -q -19 -T0 -f -o "$OUT"
chmod 0644 "$OUT"
echo "Built: $OUT"
