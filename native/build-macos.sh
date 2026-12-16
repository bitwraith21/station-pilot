#!/bin/sh
# Build a disk image without touching the user's installed app or profile.
set -eu

case "$(uname -sm)" in
  "Darwin arm64") arch=arm64; platform=macOS-arm64 ;;
  "Darwin x86_64") arch=x86_64; platform=macOS-x64 ;;
  *) echo "Build the DMG on an Intel or Apple Silicon Mac." >&2; exit 1 ;;
esac
if [ -n "${2:-}" ] && [ "$2" != "$platform" ]; then
  echo "Expected $2, running on $platform." >&2
  exit 1
fi

here=$(cd "$(dirname "$0")" && pwd)
out=${1:-"$here/dist"}
mkdir -p "$out"
out=$(cd "$out" && pwd)
version=$(awk -F '"' '/^version = / {print $2; exit}' "$here/Cargo.toml")
test -n "$version"
name="Station-Pilot-$version-$platform"
work=$(mktemp -d "$out/.macos.XXXXXXXX")
mount="$work/mounted"
attached=false
cleanup() {
  if [ "$attached" = true ]; then
    hdiutil detach "$mount" -quiet || return 1
  fi
  rm -rf -- "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export PATH="$CARGO_HOME/bin:$PATH"
command -v cargo >/dev/null || { echo "Install Rust before packaging." >&2; exit 1; }
mkdir "$work/home" "$work/tmp" "$work/image"
HOME="$work/home" TMPDIR="$work/tmp/" sh "$here/install.sh"
app="$work/home/Applications/Station Pilot.app"
exe=Contents/MacOS/station-pilot-native
plutil -lint "$app/Contents/Info.plist"
test "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$version"
test "$(lipo -archs "$app/$exe")" = "$arch"
codesign --verify --deep --strict "$app"

ditto -c -k --keepParent "$app" "$work/$name.zip"
ditto "$app" "$work/image/Station Pilot.app"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname "Station Pilot" -srcfolder "$work/image" \
  -fs HFS+ -format UDZO "$work/$name.dmg"
hdiutil verify "$work/$name.dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$work/$name.dmg"
attached=true
test "$(readlink "$mount/Applications")" = /Applications
test -x "$mount/Station Pilot.app/$exe"
cmp "$app/$exe" "$mount/Station Pilot.app/$exe"
codesign --verify --deep --strict "$mount/Station Pilot.app"
hdiutil detach "$mount"
attached=false
mv -f "$work/$name.dmg" "$work/$name.zip" "$out/"
cd "$out"
shasum -a 256 "$name.dmg" "$name.zip" > "$name-SHA256SUMS.txt"
cat "$name-SHA256SUMS.txt"
