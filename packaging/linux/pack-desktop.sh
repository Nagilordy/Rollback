#!/bin/bash
# Packs Rollback-PC-x86_64.AppImage: Rollback for the PC (desktop/) with its own LGPL
# video engine. Used by .github/workflows/desktop.yml and locally, so both pack the same way.
#
#   packaging/linux/pack-desktop.sh <LGPL prefix> <out dir> [bigpicture]
#
# <LGPL prefix>: the output of build-lgpl-libmpv.sh (<work dir>/prefix).
# Run from the repo root after `cargo build --release` in desktop/.
#
# With `bigpicture`: Rollback-BigPicture-x86_64.AppImage, the PC app with the mode for the TV. An app
# of its own (name, settings), so either can be deleted without touching the other. Build it first:
#   cargo build --release --features bigpicture --target-dir target/bigpicture
set -euo pipefail
REPO=$(pwd)
LGPL=$(realpath "${1:?usage: $0 <LGPL prefix> <out dir>}")/lib
OUT=$(realpath -m "${2:?usage: $0 <LGPL prefix> <out dir>}")
case "${3:-}" in
  '') NAME="Rollback PC"; ID=rollback; FILE=Rollback-PC-x86_64.AppImage; BUILT=target/release ;;
  bigpicture) NAME="Rollback Big Picture"; ID=rollback-bigpicture; FILE=Rollback-BigPicture-x86_64.AppImage; BUILT=target/bigpicture/release ;;
  *) echo "Unknown build: $3"; exit 1 ;;
esac
BIN=${ROLLBACK_BIN:-$REPO/desktop/$BUILT/rollback}
[ -x "$BIN" ] || { echo "No release build at $BIN"; exit 1; }
# The right one of the two: they must never end up in each other's file.
"$BIN" --version | grep -q "^${NAME% PC} [0-9]" || { echo "$BIN is not $NAME"; exit 1; }
[ -e "$LGPL/libmpv.so.2" ] || { echo "No libmpv.so.2 in $LGPL"; exit 1; }

mkdir -p "$OUT"; cd "$OUT"; rm -rf AppDir
mkdir -p AppDir/usr/bin AppDir/usr/share/doc/rollback
cp "$BIN" AppDir/usr/bin/rollback
cp "$REPO/LICENSE" "$REPO/THIRD_PARTY_NOTICES.md" "$REPO/desktop/assets/Inter-OFL.txt" AppDir/usr/share/doc/rollback/
cp -r "$LGPL/../share/doc/rollback-lgpl" AppDir/usr/share/doc/
python3 "$REPO/desktop/tools/licences.py" AppDir/usr/share/doc/rollback/rust-crates.txt
cat > "$ID.desktop" <<D
[Desktop Entry]
Type=Application
Name=$NAME
Comment=Watch your Jellyfin library
Exec=rollback
Icon=rollback
StartupWMClass=$ID
Categories=AudioVideo;Video;Player;
D

# The packing tool, at a fixed version and checksum.
[ -f linuxdeploy-x86_64.AppImage ] || curl -fsSLO https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
echo "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  linuxdeploy-x86_64.AppImage" | sha256sum -c -
chmod +x linuxdeploy-x86_64.AppImage

export LD_LIBRARY_PATH="$LGPL${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" APPIMAGE_EXTRACT_AND_RUN=1
./linuxdeploy-x86_64.AppImage --appdir AppDir --executable AppDir/usr/bin/rollback --library "$LGPL/libmpv.so.2" \
  --exclude-library "libudev.so*" --desktop-file "$ID.desktop" --icon-file "$REPO/packaging/rollback.png"
unset LD_LIBRARY_PATH
# (libudev, for controllers, comes from the system: it has to match the udev running there.)

# Licence checks: nothing GPL-only, and the LGPL libmpv / FFmpeg and no other.
bad=$(find AppDir \( -name '*jbig*' -o -name 'libpostproc*' -o -name 'librubberband*' -o -name 'libfftw3*' -o -name 'libx264*' -o -name 'libx265*' -o -name 'libxvid*' \))
[ -z "$bad" ] || { echo "Must not ship: $bad"; exit 1; }
id() { readelf -n "$1" | sed -n 's/.*Build ID: //p'; }
for l in libmpv.so.2 libavcodec.so.61 libavformat.so.61 libavfilter.so.10 libavutil.so.59; do
  [ -n "$(id "$LGPL/$l")" ] && [ "$(id "AppDir/usr/lib/$l")" = "$(id "$LGPL/$l")" ] || { echo "$l is not the LGPL build"; exit 1; }
done
# Without this filter Dolby Vision 5 films are pink and green.
grep -q 'GPU filters from libplacebo' AppDir/usr/lib/libavfilter.so.10 \
  || { echo "FFmpeg has no Dolby Vision conversion step (libplacebo filter)"; exit 1; }
# And the engine starts with the files that ship.
AppDir/usr/bin/rollback --check-engine

OUTPUT=$FILE ./linuxdeploy-x86_64.AppImage --appdir AppDir --exclude-library "libudev.so*" --output appimage
[ ! -e AppDir/usr/lib/libudev.so.1 ] || { echo "Must not ship: libudev"; exit 1; }
ls -la "$OUT/$FILE"
