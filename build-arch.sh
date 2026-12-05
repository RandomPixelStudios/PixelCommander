#!/bin/sh
# Builds dist/pixelcommander-<version>-1-any.pkg.tar.zst (Arch Linux) without makepkg/fakeroot.
# Needs bsdtar and zstd. With base-devel installed, `makepkg -si` with the PKGBUILD works too.
set -e
umask 022
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^__version__ = "\(.*\)"/\1/p' pixelcommander/__init__.py)
PKG=pixelcommander
BUILD=$(mktemp -d)
P="$BUILD/pkg"
trap 'rm -rf "$BUILD"' EXIT

install -d "$P/usr/share/$PKG/pixelcommander"
install -m 0644 pixelcommander/*.py pixelcommander/pixelcommander.png "$P/usr/share/$PKG/pixelcommander/"
install -Dm 0755 packaging/pixelcommander.sh "$P/usr/bin/pixelcommander"
install -Dm 0644 packaging/pixelcommander.desktop "$P/usr/share/applications/pixelcommander.desktop"
install -Dm 0644 pixelcommander/pixelcommander.png "$P/usr/share/pixmaps/pixelcommander.png"
install -Dm 0644 LICENSE "$P/usr/share/licenses/$PKG/LICENSE"
install -Dm 0644 README.md "$P/usr/share/doc/$PKG/README.md"

cat > "$P/.PKGINFO" <<INFO
pkgname = $PKG
pkgbase = $PKG
pkgver = $VERSION-1
pkgdesc = Two-panel file manager in the style of Total Commander
url = https://github.com/RandomPixelStudios/PixelCommander
builddate = $(date +%s)
packager = RandomPixelStudios
size = $(du -sb "$P/usr" | cut -f1)
arch = any
license = MIT
depend = python
depend = python-pyqt6
optdepend = python-paramiko: SFTP connections
optdepend = qt6-svg: SVG file type icons
optdepend = xdg-utils: open files with default applications
optdepend = gvfs: network connections
optdepend = gvfs-smb: SMB network shares
optdepend = 7zip: 7z archive support
optdepend = unrar: RAR archive support
INFO

mkdir -p dist
OUT="$PWD/dist/$PKG-$VERSION-1-any.pkg.tar.zst"
cd "$P"
LANG=C bsdtar -czf .MTREE --format=mtree --uid 0 --gid 0 --uname root --gname root \
    --options='!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link' .PKGINFO usr
LANG=C bsdtar -cf - --uid 0 --gid 0 --uname root --gname root .MTREE .PKGINFO usr | zstd -q -19 -T0 -f -o "$OUT"
chmod 0644 "$OUT"
echo "Gebaut: $OUT"
