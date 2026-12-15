#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
test "$(uname -m)" = x86_64
out=${1:-"$PWD/dist"}
mkdir -p "$out"
out=$(realpath "$out")
cargo build --release --locked
binary="${CARGO_TARGET_DIR:-target}/release/station-pilot-native"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
deb="$stage/deb"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<'EOF'
Package: station-pilot-native
Version: 0.5.0
Architecture: amd64
Maintainer: Station Pilot <bitwraith21@users.noreply.github.com>
Depends: libasound2, libasound2-plugins, libgtk-3-0, libxdo3, libayatana-appindicator3-1, libxkbcommon-x11-0, libgl1, libegl1, libx11-6, libxcb1, libgcc-s1, libc6 (>= 2.35)
Description: Station Pilot dual-deck audio workstation
EOF
cat > "$stage/station-pilot-native.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Station Pilot
Comment=Dual-deck radio playout
Exec=station-pilot-native
Icon=station-pilot-native
Categories=AudioVideo;Audio;
Terminal=false
EOF
install -Dm755 "$binary" "$deb/usr/bin/station-pilot-native"
install -Dm644 ../icon.png "$deb/usr/share/pixmaps/station-pilot-native.png"
install -Dm644 ../LICENSE "$deb/usr/share/doc/station-pilot-native/copyright"
install -Dm644 "$stage/station-pilot-native.desktop" "$deb/usr/share/applications/station-pilot-native.desktop"
dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/station-pilot_0.5.0_amd64.deb"
app="$stage/StationPilot.AppDir"
mkdir -p "$app"
cp -a "$deb/usr" "$app/"
cp "$stage/station-pilot-native.desktop" "$app/"
cp ../icon.png "$app/station-pilot-native.png"
ln -s station-pilot-native.png "$app/.DirIcon"
cat > "$app/AppRun" <<'EOF'
#!/bin/sh
base=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$base/usr/bin/station-pilot-native" "$@"
EOF
chmod +x "$app/AppRun"
tool="$stage/appimagetool"
curl --proto '=https' -fsSL --retry 3 https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage -o "$tool"
printf '%s  %s\n' ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$tool" | sha256sum -c -
chmod +x "$tool"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" "$app" "$out/Station-Pilot-0.5.0-Linux-x64.AppImage"

