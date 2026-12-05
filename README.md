# PixelCommander

PixelCommander is a dual-pane file manager for Linux and Windows,
written in Python.

## Features

- Dual-pane file management
- Tabbed directories
- File copying, moving and deletion
- Keyboard shortcuts
- Custom icons and interface
- Linux and Windows support

## Platform

Developed for Linux; Windows builds are available too. Linux-only features
(GVFS network mounts, Unix owners/groups) are not available on Windows.

## Download

All packages are on the [releases page](https://github.com/RandomPixelStudios/PixelCommander/releases):

| System | File |
|---|---|
| Windows (installer) | `PixelCommander-<version>-windows-setup.exe` or `…-windows.msi` |
| Windows (portable, no install) | `PixelCommander-<version>-windows-portable.zip` – settings are stored next to the .exe |
| Debian / Ubuntu | `pixelcommander_<version>_all.deb` |
| Arch Linux | `pixelcommander-<version>-1-any.pkg.tar.zst` |
| Any Linux | `PixelCommander-<version>-x86_64.AppImage` |

## Status

Actively developed.

## License

See the LICENSE file.

## Installation on Arch Linux

```sh
git clone https://github.com/RandomPixelStudios/PixelCommander
cd PixelCommander
makepkg -si
```

Optional: `sudo pacman -S python-paramiko qt6-svg 7zip gvfs` for SFTP, SVG icons, 7z archives and network shares.
