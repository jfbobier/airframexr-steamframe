#!/bin/bash
# Installs the AirFrameXR client on the Steam Frame, from the unpacked release folder:
#   ~/Applications/airframexr-steamframe + an application entry (for Steam's "Add a Non-Steam Game").
set -euo pipefail
SRC="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
DEST="$HOME/Applications/airframexr-steamframe"

if [ "$(uname -m)" != aarch64 ]; then
    echo "This is the Steam Frame (arm64) build; this machine is $(uname -m)." >&2
    exit 1
fi

mkdir -p "$DEST" "$HOME/.local/share/applications"
install -m 755 "$SRC/airframexr-steamframe" "$SRC/airframexr-steamframe.sh" "$DEST/"
install -m 644 "$SRC/LICENSE" "$SRC/TESTING.md" "$DEST/"

cat > "$HOME/.local/share/applications/airframexr-steamframe.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=AirFrameXR
Comment=Wireless PC VR from the AirFrameXR streamer
Exec=$DEST/airframexr-steamframe.sh
Terminal=false
Categories=Game;
DESKTOP

echo "Installed in $DEST"
echo "Next: in Steam, Add a Non-Steam Game > AirFrameXR (or browse to $DEST/airframexr-steamframe.sh),"
echo "then start it from your library. Log: ~/.local/state/airframexr/steamframe.log"
