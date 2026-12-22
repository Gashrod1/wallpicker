#!/bin/bash
# Compile et installe wallpicker dans ~/.local
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
lib=$(find target/release -name libsteam_api.so -printf '%T@ %p\n' | sort -rn | head -1 | cut -d' ' -f2-)
[[ -n "$lib" ]] || { echo "libsteam_api.so introuvable" >&2; exit 1; }
install -Dm755 "$lib" ~/.local/lib/wallpicker/libsteam_api.so
install -Dm755 target/release/wallpicker ~/.local/bin/wallpicker
install -Dm755 scripts/wallpaper-engine ~/.local/bin/wallpaper-engine
mkdir -p ~/.local/share/applications
sed "s|@BIN@|$HOME/.local/bin/wallpicker|" assets/local.wallpicker.desktop > ~/.local/share/applications/local.wallpicker.desktop
for cmd in linux-wallpaperengine hyprctl jq; do
    command -v $cmd >/dev/null || echo "Attention : $cmd est introuvable (voir le README)"
done
echo "Installé."
