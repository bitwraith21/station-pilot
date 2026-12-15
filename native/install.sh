#!/bin/sh
set -eu
cd "$(dirname "$0")"
case $(uname -s) in
  Darwin) dest="$HOME/Applications/Station Pilot.app"
          profile="$HOME/Library/Application Support/Station Pilot/data/Native"
          if [ -e "$dest" ] && [ "$(defaults read "$dest/Contents/Info" CFBundleIdentifier 2>/dev/null || true)" != org.stationpilot.native ]; then
            echo 'A different Station Pilot app is using this location. Move it aside before continuing.' >&2
            exit 1
          fi;;
  Linux) dest="$HOME/.local/bin/station-pilot-native"
         data="${XDG_DATA_HOME:-$HOME/.local/share}"
         profile="$data/station-pilot/data/Native";;
  *) echo 'Use the x64 MSI for Windows.' >&2; exit 1;;
esac
if [ "${1:-}" = --uninstall ]; then
  if [ "$(uname -s)" = Darwin ]; then
    rm -rf -- "$dest"
  else
    rm -f -- "$dest" "$data/applications/station-pilot-native.desktop" "$data/icons/hicolor/256x256/apps/station-pilot-native.png"
  fi
  printf 'Delete the Station Pilot profile, including the library index and queue? [y/N] '
  read -r answer || answer=n
  case "$answer" in
    Y|y) case "$profile" in
      "$HOME"/Applications/*) exit 1;;
      /*/station-pilot/data/Native|"$HOME/Library/Application Support/Station Pilot/data/Native") rm -rf -- "$profile";;
      *) echo 'Unknown data path, keeping the profile.';;
    esac;;
  esac
  exit
fi
if [ "$(uname -s)" = Linux ] && command -v apt-get >/dev/null; then
  sudo apt-get update
  sudo apt-get install -y build-essential pkg-config libasound2-dev libasound2-plugins libgtk-3-dev libxdo-dev libayatana-appindicator3-dev libxkbcommon-x11-0 libgl1 libegl1 curl
fi
if [ "$(uname -s)" = Darwin ] && ! xcode-select -p >/dev/null 2>&1; then
  xcode-select --install
  echo 'Run this command again after the Xcode Command Line Tools finish installing.'
  exit 1
fi
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null; then
  curl -fsSL --proto '=https' https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
cargo build --locked --release
binary="${CARGO_TARGET_DIR:-target}/release/station-pilot-native"
if [ "$(uname -s)" = Darwin ]; then
  mkdir -p "$dest/Contents/MacOS" "$dest/Contents/Resources"
  install -m755 "$binary" "$dest/Contents/MacOS/station-pilot-native"
  ico=$(mktemp -d)/StationPilot.iconset
  mkdir "$ico"
  for n in 16 32 128 256 512; do
    sips -z "$n" "$n" ../assets/station-pilot-logo-2048.png --out "$ico/icon_${n}x${n}.png" >/dev/null
    double=$((n*2))
    sips -z "$double" "$double" ../assets/station-pilot-logo-2048.png --out "$ico/icon_${n}x${n}@2x.png" >/dev/null
  done
  iconutil -c icns "$ico" -o "$dest/Contents/Resources/StationPilot.icns"
  cat > "$dest/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
 <key>CFBundleExecutable</key><string>station-pilot-native</string>
 <key>CFBundleIconFile</key><string>StationPilot.icns</string>
 <key>CFBundleIdentifier</key><string>org.stationpilot.native</string>
 <key>CFBundleName</key><string>Station Pilot</string>
 <key>CFBundleShortVersionString</key><string>0.5.0</string>
 <key>CFBundleVersion</key><string>0.5.0</string>
 <key>CFBundlePackageType</key><string>APPL</string>
 <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
  codesign --force --sign - "$dest"
else
  install -Dm755 "$binary" "$dest"
  install -Dm644 ../icon.png "$data/icons/hicolor/256x256/apps/station-pilot-native.png"
  mkdir -p "$data/applications"
  cat > "$data/applications/station-pilot-native.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Station Pilot
Exec="$dest"
Icon=station-pilot-native
StartupWMClass=station-pilot-native
Categories=AudioVideo;Audio;
Terminal=false
EOF
fi
echo "Installed $dest"

