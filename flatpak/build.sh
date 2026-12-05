#!/bin/sh
# Builds and installs the Flatpak locally (user installation), then exports dist/PixelCommander.flatpak
# Needs: flatpak, flatpak-builder (sudo pacman -S flatpak flatpak-builder)
set -e
cd "$(dirname "$0")"
ID=io.github.randompixelstudios.PixelCommander
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --install-deps-from=flathub --force-clean --install --repo=repo build-dir $ID.yml
mkdir -p ../dist
flatpak build-bundle repo ../dist/PixelCommander.flatpak $ID
echo "Installiert. Start: flatpak run $ID"
echo "Bundle: $(cd ../dist && pwd)/PixelCommander.flatpak"
