# Maintainer: RandomPixelStudios
pkgname=pixelcommander-git
_pkgname=pixelcommander
pkgver=1.10.0
pkgrel=1
pkgdesc="Two-panel file manager in the style of Total Commander"
arch=('any')
url="https://github.com/RandomPixelStudios/PixelCommander"
license=('MIT')
depends=('python' 'python-pyqt6')
makedepends=('git')
provides=('pixelcommander')
conflicts=('pixelcommander')
optdepends=('python-paramiko: SFTP connections'
            'qt6-svg: SVG file type icons'
            'xdg-utils: open files with default applications'
            'gvfs: network connections'
            'gvfs-smb: SMB network shares'
            '7zip: 7z archive support'
            'unrar: RAR archive support')
source=("$_pkgname-src::git+$url.git")
pkgver() {
    cd "$_pkgname-src"
    printf "%s.r%s.g%s" "$(sed -n 's/^__version__ = "\(.*\)"/\1/p' pixelcommander/__init__.py)" "$(git rev-list --count HEAD)" "$(git rev-parse --short HEAD)"
}

sha256sums=('SKIP')

package() {
    cd "$_pkgname-src"
    install -d "$pkgdir/usr/share/$_pkgname/pixelcommander"
    install -m644 pixelcommander/*.py pixelcommander/pixelcommander.png "$pkgdir/usr/share/$_pkgname/pixelcommander/"
    install -Dm755 packaging/pixelcommander.sh "$pkgdir/usr/bin/pixelcommander"
    install -Dm644 packaging/pixelcommander.desktop "$pkgdir/usr/share/applications/pixelcommander.desktop"
    install -Dm644 pixelcommander/pixelcommander.png "$pkgdir/usr/share/pixmaps/pixelcommander.png"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$_pkgname/LICENSE"
    install -Dm644 README.md "$pkgdir/usr/share/doc/$_pkgname/README.md"
}
