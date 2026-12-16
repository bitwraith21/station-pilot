# Station Pilot 0.5.0

This 0.5.0 test build uses Rust for the desktop and audio engine. Keep 0.4.12 available for rollback. Validate the build off air before using it for a broadcast.

## Install

- On Windows, choose Station-Pilot-0.5.0-Windows-arm64.msi for Snapdragon or Station-Pilot-0.5.0-Windows-x64.msi for Intel and AMD PCs. Use one architecture per installation. The per-user installer includes an optional launch checkbox. For unattended setup, use `msiexec /i Station-Pilot-0.5.0-Windows-arm64.msi /qn /norestart` or substitute the x64 filename.
- On Ubuntu 22.04 or a compatible Linux desktop, check `dpkg --print-architecture`. For arm64 run `sudo apt install ./station-pilot_0.5.0_arm64.deb`. For amd64 use `sudo apt install ./station-pilot_0.5.0_amd64.deb`. Alternatively, mark the matching Linux-arm64 or Linux-x64 AppImage executable and launch it with the same system libraries. Use `--appimage-extract-and-run` if FUSE is unavailable. A 32-bit ARM installation cannot run the ARM64 build.
- On macOS, use **macOS-arm64.dmg** for Apple Silicon or **macOS-x64.dmg** for Intel. Open the image and drag Station Pilot to Applications. The app is ad hoc signed for testing and has not been notarized.
- To install from source on macOS or Linux, run `sh native/install.sh` from the extracted source root. This builds on the current machine and needs internet for missing tools and packages. The macOS path creates the app in ~/Applications.

The Linux build uses GTK 3 and AppIndicator for the tray, libxdo, libxkbcommon-x11, OpenGL/EGL, ALSA and ALSA plugins. The Debian installer declares these packages. Tray availability depends on the desktop environment. The app needs working graphics and audio drivers. No WebView2, WebKitGTK, Tauri or bundled Chromium is used for the desktop.

### Windows compatibility and themes

The Windows packages target 64-bit Windows 10 and 11 with an OpenGL 2.0 or newer graphics driver. Use x64 on Intel or AMD and ARM64 on Windows on Arm. Windows 7, 8.1 and 32-bit Windows are outside the supported targets.

Under **Settings → Display and local time → Theme**, choose **System** to follow the desktop appearance, or **Dark** or **Light** to keep a fixed theme. The choice takes effect immediately and is saved in your profile and JSON backup. Profiles without a theme start in Dark. On Linux, System reads the GNOME color preference or GTK theme. If the desktop reports no appearance, the player falls back to Dark.

A shared OBS dock follows the player on the next settings refresh. A separate dock saves its own choice and uses the browser's color preference for System.

### Dock and system tray

Use the window's minimize button to keep it in the taskbar or dock. **Keep in tray** deliberately hides it on Windows and X11. To restore the window, use **Open Station Pilot** in the tray menu or launch the same app again. On Windows a left click on the tray icon also restores the window. **Quit Station Pilot** ends playback and disconnects the OBS dock.

On Mint, install the DEB for a registered launcher. If upgrading a 0.5.0 preview, use `sudo apt install --reinstall ./station-pilot_0.5.0_amd64.deb` on Intel or AMD. For ARM64 use the arm64 package. If an old pin still points to a different executable, remove the pin and pin the new launcher from the applications menu.

Station Pilot uses X11 or XWayland when available for reliable hiding and restoring. On a Wayland-only desktop the compositor controls restoration, so **Keep in tray** minimizes the window. Use the desktop overview or dock to bring it back.

Quit before upgrading. Uninstall the MSI in Windows Settings or run `sudo apt remove station-pilot-native` for the DEB. Both retain your profile. Remove an AppImage by deleting that executable. For a source install, run `sh native/install.sh --uninstall` and select whether to retain the profile.

## Build a macOS disk image

On a Mac with Xcode Command Line Tools and stable Rust, run `sh native/build-macos.sh` from the source root. The script uses a temporary app bundle and leaves your installed copy and profile alone. It writes a DMG, an app ZIP and SHA-256 checksums to `native/dist`. Use `sh native/build-macos.sh /path/to/output` to select a different folder.

The **Station Pilot Unix packages** GitHub Actions workflow runs the same script on Apple Silicon and Intel. Run it manually on a branch containing this workflow or push a matching release tag. Download the **Station-Pilot-macOS-arm64** or **Station-Pilot-macOS-x64** artifact and extract it. The workflow verifies the mounted image, app signature, executable and Applications shortcut. It does not publish a GitHub release.

Open the DMG and drag **Station Pilot** to **Applications**. Quit the old app before replacing it. A copy previously installed with `native/install.sh` lives in `~/Applications`. Use that folder instead if you want to replace that copy. The build uses an ad hoc signature for testing. Public distribution still needs Apple Developer ID signing and notarization.

## Graphics recovery

The native display needs OpenGL 2.0 or newer, including in software mode. On Windows and Linux, clearing **Prefer hardware acceleration** requests software rendering at the next start. If the software renderer fails to initialize, the app retries once with automatic graphics. If the driver exits abruptly, open the app again. A successful recovery restores the graphics preference. The library and queue stay in place.

To force automatic graphics on this build, quit Station Pilot and run the command for your platform.

- Windows PowerShell — `& "$env:LOCALAPPDATA\StationPilotNative\StationPilotNative.exe" --reset-graphics`
- Linux — `station-pilot-native --reset-graphics` or pass the same flag to the AppImage.
- macOS — `"$HOME/Applications/Station Pilot.app/Contents/MacOS/station-pilot-native" --reset-graphics`. macOS uses automatic graphics.

If automatic graphics also fails, check that the graphics driver in the current desktop session provides OpenGL 2.0 or newer. To reduce rendering work while keeping acceleration available, turn off Deck waveforms or Rotate platters in Settings.

## Move from 0.4.12

1. In 0.4.12 export your settings and linked music to JSON. Quit the old app, including the tray process, so its OBS port is free.
2. Start Station Pilot. Open Settings, choose Import JSON, review the files, and locate missing originals if needed. Use a trusted backup. Restore replaces the native profile, so export it first if you already have native data.
3. Open Output and choose a device. Done switches and saves the output, even while playing. Apply output switches without closing the dialog. The connected device and sample rate appear in green. Test output applies the selection and plays a tone while both decks are idle. Changing devices can briefly interrupt playback. Check routing off air before a broadcast.
4. Check the queue, schedule, categories and any offline drives before going on air. The old JSON export omits queue, schedule and history. The native JSON profile includes these. Legacy browser-only handles and copied audio may need relinking. Scanning a folder creates links to originals.

Native data lives under the existing user data directory in a separate Native subfolder. The database is studio.sqlite. The dock preferences and independent file grants are copied on first launch when available.

- Windows — %LOCALAPPDATA%/StationPilot/Data/Native
- macOS — ~/Library/Application Support/Station Pilot/data/Native
- Linux — $XDG_DATA_HOME/station-pilot/data/Native or ~/.local/share/station-pilot/data/Native

## Playout

- Drag audio or folders to the library to preview the import. Embedded artist and title tags take priority. The filename fallback expects Title - Artist. Use Swap titles and artists to reverse the preview.
- Click multiple rows or Shift-click a range. Drag to the queue, a deck or a platter. A deck drop replaces the previous track and stays cued. Additional tracks go to the front of the queue. A direct drop onto the queue or deck skips the library confirmation.
- Take next and Auto advance alternate Deck A → B → A. If the opposite deck is cued, playback starts from its current position with its pitch and trim. An empty deck takes the first queued song. The outgoing deck fades down as the other takes over. A handoff centers the manual crossfader. Adjust the overlap under Output → Transition overlap. Short tracks can shorten the fade.
- Once the outgoing deck is silent, its old track clears and the next queued track fades into view, marked CUED • NEXT. It stays silent until played. Its row remains in the queue until playback starts. Changing the first row updates the automatic cue. Dropping a different song on the deck gives it priority.
- Drop new tracks anywhere on the queue to append them. To insert between songs, keep dragging over the queue until the green line appears. Move the line to the desired position and release. Leaving the queue restarts the timer. Reordering tracks already in the queue is immediate.
- Settings → Playout queue → Hold to insert defaults to 1.5 seconds. Choose 1.0 to 2.0 seconds in 0.1-second steps. JSON backups include the delay. The shared OBS dock follows the desktop setting and a separate dock has its own control.
- Eject clears the track, artwork and waveform. A playing deck asks for confirmation and continues playing while you decide. Choose Stop and eject to cut off the track or Cancel to keep playing. Cued and stopped decks eject immediately. Linked files and queue entries stay intact.
- If both decks are playing, Take next fades out the program deck and continues the other at its current position. Auto advance waits for a free deck. Rotation uses eligible tracks in title order when the queue is empty. Right-click a queue row for stop markers. A stop marker cues the next track without starting it.
- Station Pilot scans both channels of queued and rotation tracks before playback. For leading silence of at least half a second, playback starts about 40 ms before the first sustained audio at or above −60 dBFS. Very quiet openings below that level can be skipped. History records skipped time. Fully silent files are skipped. Manual deck drops retain the original start, and source files stay unchanged.
- Est. Start updates every second while idle, assuming you press Play now. The first queued track starts immediately on an empty deck. A cued or paused track plays its remaining time first, allowing for speed and overlap. The second line shows the offset from Play while idle and counts down during playback. Start times stay steady during normal playback and recalculate after a seek. A dash means the start depends on a stop marker or an unknown duration.
- Use the wheel over pitch, trim and processor sliders. Drag the waveform to seek or the platter to scratch. Key lock uses overlapping audio grains. It can introduce artifacts, especially on transients.
- Processor offers 20 presets, EQ, high-pass filtering, compression and a stereo-linked sample peak limiter. The LIM meter reads gain reduction in dB. This is not a true-peak or broadcast compliance meter.
- Schedule inserts at the front of the queue in local time while the app runs. Weekly, monthly and yearly events match the start date. A nonexistent calendar date is skipped. History retains up to 10,000 entries.
- Windows supports opt-in update checks against bitwraith21/station-pilot on GitHub. Upload Station-Pilot-X.Y.Z-Windows-arm64.msi and Station-Pilot-X.Y.Z-Windows-x64.msi to support both architectures. Each build checks for its own installer and a GitHub SHA-256 digest. Download and installation require explicit confirmation. Only the check can run automatically.

## OBS

In Settings enable the local dock and apply. Copy the private URL to OBS Custom Browser Docks on the same computer. The URL contains a private token. Avoid showing it on air. Keep the same port to retain the OBS browser storage origin.

The browser interface, Web Audio player and WebAssembly DSP run inside OBS. Sharing mirrors library and supported preferences while preserving separate queues, history and playback. Separate mode keeps independent links. Quitting Station Pilot stops its loopback service. The desktop player can run with the dock turned off.

## Develop

Run `cargo test --release --locked` or `cargo run --release --locked` from this native directory with a recent stable Rust toolchain. Keep the repository layout intact. The web files and pilot_dsp.wasm one directory up are embedded only for the optional OBS dock. The native audio path uses CPAL and Symphonia with a bounded decode window and a separate mixing thread. The interface uses egui and eframe. SQLite stores a serialized native profile.

Use `./build-windows.ps1 -WixDir C:\path\to\wix3` with WiX 3.14, Rust and a Windows resource compiler. For Windows ARM64, add `-Architecture arm64`. An x64 GNU Rust host can cross-compile with LLVM-MinGW. Put its bin directory after the x64 GNU compiler on PATH. In PowerShell run the following from the native directory.

```powershell
rustup target add aarch64-pc-windows-gnullvm
$env:CC_aarch64_pc_windows_gnullvm = "aarch64-w64-mingw32-clang"
$env:AR_aarch64_pc_windows_gnullvm = "aarch64-w64-mingw32-ar"
$env:CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_LINKER = "aarch64-w64-mingw32-clang"
./build-windows.ps1 -WixDir C:\path\to\wix3 -Architecture arm64
```

Run `bash native/build-linux.sh` from the repository root on an ARM64 or x64 Debian-based host with dpkg-dev and the development packages in install.sh. The script selects the host packaging tool and checks the executable and AppImage runtime against the target architecture. Cross-compiling Linux ARM64 on x64 requires the Rust target aarch64-unknown-linux-gnu, the corresponding GCC cross toolchain, and ARM64 GTK, ALSA and tray development libraries in a separate sysroot. For a sysroot at /opt/pilot-cross/sysroot use the following.

```bash
rustup target add aarch64-unknown-linux-gnu
export CARGO_BUILD_TARGET=aarch64-unknown-linux-gnu
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
export AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar
sysroot=/opt/pilot-cross/sysroot
libs=$sysroot/usr/lib/aarch64-linux-gnu
export PKG_CONFIG_SYSROOT_DIR_aarch64_unknown_linux_gnu=$sysroot
export PKG_CONFIG_LIBDIR_aarch64_unknown_linux_gnu=$libs/pkgconfig:$sysroot/usr/share/pkgconfig
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-L native=$libs -L native=$sysroot/lib/aarch64-linux-gnu -C link-arg=--sysroot=$sysroot -C link-arg=-Wl,-rpath-link,$libs:$sysroot/lib/aarch64-linux-gnu"
bash native/build-linux.sh
```

Playback targets local MP3, PCM WAV, FLAC, Ogg Vorbis, AAC/M4A, ALAC and AIFF sources supported by the decoder. WMA and Opus are not included. Only WAV and FLAC received playback checks here. Linux uses ALSA devices and system plugins for PulseAudio or PipeWire. A physical Mint system, HDMI routing, sustained unattended operation, a live OBS session, macOS desktop playback and live application upgrades still need validation.

