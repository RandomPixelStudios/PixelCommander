#!/bin/sh
# Builds dist/PixelCommander-<version>-x86_64.AppImage from target/release/pixelcommander.
# Needs appimagetool (downloaded automatically when missing).
set -e
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BIN=target/release/pixelcommander
[ -x "$BIN" ] || cargo build --release
BUILD=$(mktemp -d); APP="$BUILD/PixelCommander.AppDir"; trap 'rm -rf "$BUILD"' EXIT
install -Dm 0755 "$BIN" "$APP/usr/bin/pixelcommander"
strip "$APP/usr/bin/pixelcommander"
install -Dm 0644 packaging/pixelcommander.desktop "$APP/usr/share/applications/pixelcommander.desktop"
install -Dm 0644 assets/pixelcommander.png "$APP/usr/share/icons/hicolor/256x256/apps/pixelcommander.png"
cp packaging/pixelcommander.desktop "$APP/pixelcommander.desktop"
cp assets/pixelcommander.png "$APP/pixelcommander.png"
ln -s pixelcommander.png "$APP/.DirIcon"
cat > "$APP/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/pixelcommander" "$@"
RUN
chmod 0755 "$APP/AppRun"
TOOL=$(command -v appimagetool || true)
if [ -z "$TOOL" ]; then
    TOOL="$BUILD/appimagetool"
    curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
    chmod +x "$TOOL"
fi
mkdir -p dist
OUT="dist/PixelCommander-$VERSION-x86_64.AppImage"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream "$APP" "$OUT"
echo "Built: $OUT"
