#!/bin/sh
# Builds dist/PixelCommander-<version>-x86_64.AppImage
# Bundles a portable Python (python-build-standalone) with PyQt6 + paramiko, so it runs on any x86_64 Linux.
# Downloads: python-build-standalone, appimagetool (GitHub) and PyQt6/paramiko (PyPI).
set -e
umask 022
cd "$(dirname "$0")"
PY_URL="https://github.com/astral-sh/python-build-standalone/releases/download/20261201/cpython-3.12.16%2B20261201-x86_64-unknown-linux-gnu-install_only.tar.gz"
TOOL_URL="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
VERSION=$(sed -n 's/^__version__ = "\(.*\)"/\1/p' pixelcommander/__init__.py)
BUILD=$(mktemp -d)
trap 'rm -rf "$BUILD"' EXIT
APP="$BUILD/AppDir"
mkdir -p "$APP/usr/share/pixelcommander" "$BUILD/dl"

echo "Downloading Python…"
curl -fsSL -o "$BUILD/dl/python.tar.gz" "$PY_URL"
tar xzf "$BUILD/dl/python.tar.gz" -C "$APP/usr"
echo "Installing PyQt6 + paramiko…"
"$APP/usr/python/bin/python3" -I -m pip install -q --no-warn-script-location --no-compile PyQt6 paramiko
# trim: tests, caches, Qt parts PixelCommander doesn't use
rm -rf "$APP/usr/python/lib/python3.12/test" "$APP/usr/python/include"
find "$APP/usr/python" -name __pycache__ -type d -prune -exec rm -rf {} +
Q="$APP/usr/python/lib/python3.12/site-packages/PyQt6/Qt6"
rm -rf "$Q/qml" "$Q/translations" "$Q"/lib/libQt6WebEngine* "$Q"/lib/libQt6Quick* "$Q"/lib/libQt6Qml* \
       "$Q"/lib/libQt6Pdf* "$Q"/lib/libQt63D* "$Q"/lib/libQt6Designer* "$Q"/lib/libQt6Multimedia*

cp -r pixelcommander "$APP/usr/share/pixelcommander/"
find "$APP/usr/share/pixelcommander" -name __pycache__ -type d -prune -exec rm -rf {} +
cp pixelcommander/pixelcommander.png "$APP/pixelcommander.png"
cp packaging/pixelcommander.desktop "$APP/pixelcommander.desktop"
cat > "$APP/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PIXELCOMMANDER_APPIMAGE=1
exec "$HERE/usr/python/bin/python3" -I -c 'import sys; sys.path.insert(0, sys.argv.pop(1)); from pixelcommander.app import main; main()' \
    "$HERE/usr/share/pixelcommander" "$@"
RUN
chmod +x "$APP/AppRun"

echo "Downloading appimagetool…"
curl -fsSL -o "$BUILD/dl/appimagetool" "$TOOL_URL"
chmod +x "$BUILD/dl/appimagetool"
mkdir -p dist
OUT="$PWD/dist/PixelCommander-$VERSION-x86_64.AppImage"
ARCH=x86_64 "$BUILD/dl/appimagetool" --appimage-extract-and-run -n "$APP" "$OUT" >/dev/null
chmod 0755 "$OUT"
echo "Built: $OUT"
