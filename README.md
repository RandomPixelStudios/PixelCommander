<p align="center">
  <img src="screenshots/banner.png" alt="PixelCommander – a fast two-panel file manager for Linux & Windows">
</p>

<p align="center">
  <a href="https://github.com/RandomPixelStudios/PixelCommander/releases/latest"><img src="https://img.shields.io/github/v/release/RandomPixelStudios/PixelCommander?style=flat-square&color=ff7a1a" alt="Latest release"></a>
  <a href="https://github.com/RandomPixelStudios/PixelCommander/releases"><img src="https://img.shields.io/github/downloads/RandomPixelStudios/PixelCommander/total?style=flat-square&color=ff9a3c" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-444?style=flat-square" alt="Linux | Windows">
  <img src="https://img.shields.io/badge/Python-PyQt6-3776ab?style=flat-square" alt="Python / PyQt6">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/RandomPixelStudios/PixelCommander?style=flat-square" alt="MIT license"></a>
</p>

<p align="center">
  <b><a href="https://github.com/RandomPixelStudios/PixelCommander/releases/latest">⬇ Download</a></b> ·
  <a href="#features">Features</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#building-from-source">Build</a>
</p>

---

**PixelCommander** is an orthodox two-panel file manager in the spirit of Total Commander.
Two folders side by side, everything reachable from the keyboard, and the tools you need every day
built in: archives, folder sync, multi-rename, checksums, SFTP and FTP – no plugins required.

<p align="center">
  <img src="media/trailer.webp" alt="PixelCommander trailer: two panels, archives, thumbnails, light/dark theme, folder sync and multi-rename" width="100%">
  <br><sub>🎬 <a href="media/trailer.mp4">Watch the full trailer in HD with music (MP4, 1 min)</a></sub>
</p>

<p align="center">
  <img src="screenshots/dark.png" alt="PixelCommander in dark mode: project folder with marked files on the left, picture thumbnails on the right">
</p>

## Features

### 🗂️ Two panels, made for speed
- Two folders side by side – copy, move and compare between them with one key
- **Tabs** in both panels, lockable tabs, folder history (Alt+↓) and a **folder hotlist** (Ctrl+D)
- Views: **full**, **brief**, **thumbnails**, **folder tree** and **quick view**
- **Quick search**: just start typing a name; **quick filter** (Ctrl+S) hides everything that does not match
- Built-in **command line** with history – run programs right in the current folder
- Drive bar with free space, drive letters (`c:`, `h:` …) even on Linux

### 📦 Archives like folders
- Open **zip, tar, tar.gz/bz2/xz/zst, 7z, rar, iso, deb, rpm …** and browse them like normal folders
- **Pack** (Alt+F5), **unpack** (Alt+F9) and **test** archives, optionally with a password (7z)

### 🔄 Compare & synchronize
- **Synchronize folders** – see at a glance what is newer, missing or different, then sync in one go
- **Compare folders** (Shift+F2) marks the differences directly in both panels
- **Compare files by content** side by side, with editing and block copy

### ✏️ Power tools
- **Multi-rename** with masks (`[N]`, `[C]` counter, `[YMD]` date …), find & replace, regex, live preview and undo
- **Find files** by name, text content, size and date – also inside archives
- **Checksums**: create and verify CRC32, MD5, SHA-1, SHA-256 and SHA-512
- **Split and combine** large files
- Change **attributes** and timestamps, create symbolic and hard links

### 🌐 Network
- Direct **SFTP** (SSH keys and ssh-agent supported) and **FTP / FTPS** connections
- On Linux additionally SMB, WebDAV and more via GVFS

### 👀 Viewer & editor
- **Lister** (F3) for text, hex and images, **image viewer** with slideshow
- Internal **editor** (F4) – or your favourite external one

### 🎨 Make it yours
- **Light, dark** or system theme, configurable fonts and colors
- Configurable **button bar** – drag programs onto it to add buttons
- Every **keyboard shortcut** can be changed

<p align="center">
  <img src="screenshots/light.png" alt="Light mode: documents on the left, the contents of a zip archive on the right" width="49%">
  <img src="screenshots/sync.png" alt="Synchronize folders dialog showing newer and missing files" width="49%">
</p>
<p align="center">
  <img src="screenshots/rename.png" alt="Multi-rename tool with a live preview of the new file names" width="70%">
</p>

## Installation

Download the file for your system from the **[latest release](https://github.com/RandomPixelStudios/PixelCommander/releases/latest)**:

| System | File | How to install |
|---|---|---|
| **Windows** | `PixelCommander-<version>-windows-setup.exe` | Run the installer |
| Windows (MSI) | `PixelCommander-<version>-windows.msi` | Double-click, or deploy with your management tools |
| Windows (portable) | `PixelCommander-<version>-windows-portable.zip` | Unzip anywhere (e.g. a USB stick) and run `PixelCommander.exe` – settings stay in the folder |
| **Debian / Ubuntu** | `pixelcommander_<version>_all.deb` | `sudo apt install ./pixelcommander_<version>_all.deb` |
| **Arch Linux** | `pixelcommander-<version>-1-any.pkg.tar.zst` | `sudo pacman -U pixelcommander-<version>-1-any.pkg.tar.zst` |
| **Any Linux** | `PixelCommander-<version>-x86_64.AppImage` | `chmod +x` the file and run it |

> [!NOTE]
> The Windows files are not code-signed yet. Windows SmartScreen may show *“Windows protected your PC”* –
> click **More info → Run anyway**.

Optional extras on Linux: `python3-paramiko` (SFTP), `7zip` / `p7zip-full` and `unrar` (more archive formats),
`gvfs` (SMB/WebDAV network shares).

## Keyboard shortcuts

The essentials – press **F1** in the app for the full list, change them in *Configuration → Settings*.

| Key | Action | Key | Action |
|---|---|---|---|
| <kbd>Tab</kbd> | Switch panel | <kbd>F3</kbd> | View |
| <kbd>F4</kbd> | Edit | <kbd>F5</kbd> | Copy |
| <kbd>F6</kbd> | Move / rename | <kbd>F7</kbd> | New folder |
| <kbd>F8</kbd> | Delete (to trash) | <kbd>Shift</kbd>+<kbd>Del</kbd> | Delete permanently |
| <kbd>Insert</kbd> / <kbd>Space</kbd> | Mark file | <kbd>Ctrl</kbd>+<kbd>A</kbd> | Mark all |
| <kbd>Alt</kbd>+<kbd>F5</kbd> | Pack | <kbd>Alt</kbd>+<kbd>F9</kbd> | Unpack |
| <kbd>Alt</kbd>+<kbd>F7</kbd> | Find files | <kbd>Ctrl</kbd>+<kbd>M</kbd> | Multi-rename |
| <kbd>Ctrl</kbd>+<kbd>S</kbd> | Quick filter | <kbd>Ctrl</kbd>+<kbd>D</kbd> | Folder hotlist |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | New tab | <kbd>Ctrl</kbd>+<kbd>W</kbd> | Close tab |
| <kbd>Ctrl</kbd>+<kbd>U</kbd> | Swap panels | <kbd>Shift</kbd>+<kbd>F2</kbd> | Compare folders |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Network connection | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | Terminal here |

## Building from source

PixelCommander is plain Python 3 with PyQt6 (PyQt5 works too).

```sh
git clone https://github.com/RandomPixelStudios/PixelCommander
cd PixelCommander
pip install PyQt6 paramiko      # or your distribution's packages
./run.sh                        # or: python3 -m pixelcommander
```

Packaging scripts:

| Script | Builds |
|---|---|
| `./build-deb.sh` | Debian/Ubuntu package |
| `./build-arch.sh` | Arch Linux package (or `makepkg -si` with the `PKGBUILD`) |
| `./build-appimage.sh` | AppImage |
| `./flatpak/build.sh` | Flatpak |
| GitHub Action `windows.yml` | Windows setup, MSI and portable zip (runs automatically for every release) |

## Platform notes

PixelCommander is developed on Linux and also runs on Windows. A few Linux-only features
(GVFS network mounts, Unix owners and groups) are not available on Windows; SFTP and FTP work everywhere.

## License

[MIT](LICENSE) © 2026 Random Pixel Studios
