#!/bin/sh
# Portions copyright (c) 2026 kay-dutch, from NoSignal, MIT.
# Build Drivey.saver, the macOS screen saver bundle.
#
#   scripts/build-mac-saver.sh            # arm64 or x86_64, whatever this Mac is
#   scripts/build-mac-saver.sh universal  # both, needs: rustup target add x86_64-apple-darwin aarch64-apple-darwin
#   scripts/build-mac-saver.sh install    # build, then copy to ~/Library/Screen Savers
#
# The result is dist/Drivey.saver.  It is ad-hoc signed; for distribution
# outside your own machines sign it with a Developer ID and notarize it.
set -eu
cd "$(dirname "$0")/.."

# DRIVEY_PROFILE=dev gives a quick unoptimised build for trying things.
PROFILE=${DRIVEY_PROFILE:-dist}
DIR=$PROFILE
[ "$PROFILE" = dev ] && DIR=debug
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=dist/Drivey.saver
LIB=libdrivey_saver.dylib

mode=${1:-native}
case "$mode" in
  universal)
    cargo build --profile "$PROFILE" -p drivey-saver --target aarch64-apple-darwin
    cargo build --profile "$PROFILE" -p drivey-saver --target x86_64-apple-darwin
    mkdir -p "target/$DIR"
    lipo -create -output "target/$DIR/$LIB" \
      "target/aarch64-apple-darwin/$DIR/$LIB" \
      "target/x86_64-apple-darwin/$DIR/$LIB"
    ;;
  native|install)
    cargo build --profile "$PROFILE" -p drivey-saver
    ;;
  *)
    echo "usage: $0 [native|universal|install]" >&2
    exit 2
    ;;
esac

rm -rf "$OUT"
mkdir -p "$OUT/Contents/MacOS" "$OUT/Contents/Resources"
sed "s/@VERSION@/$VERSION/g" crates/drivey-saver/Info.plist > "$OUT/Contents/Info.plist"
cp "target/$DIR/$LIB" "$OUT/Contents/MacOS/Drivey"
install_name_tool -id "@executable_path/../MacOS/Drivey" "$OUT/Contents/MacOS/Drivey" 2>/dev/null || true
# The picture System Settings shows in its screen saver chooser (without it,
# a generic spiral): the Industrial Zone from the driver's seat with the
# dashboard (--dashboard true --seed 7 --seconds 25, rendered at
# 1920x1248, cropped to 45:29), in the sizes and format of Apple's template:
# thumbnail.png 90x58 and thumbnail@2x.png 180x116, RGB without alpha, plus
# the same pair joined into a HiDPI thumbnail.tiff as Aerial ships it.  The
# chooser (WallpaperLegacyExtension) loads it with NSBundle
# imageForResource:"thumbnail" once and caches the tile for good (see the
# install step below).
cp assets/saver/thumbnail.png "assets/saver/thumbnail@2x.png" "$OUT/Contents/Resources/"
tiffutil -cathidpicheck assets/saver/thumbnail.png "assets/saver/thumbnail@2x.png" \
  -out "$OUT/Contents/Resources/thumbnail.tiff" 2>/dev/null
printf 'BNDL????' > "$OUT/Contents/PkgInfo"
codesign --force --sign - --timestamp=none "$OUT"
echo "built $OUT ($(lipo -archs "$OUT/Contents/MacOS/Drivey"))"

if [ "$mode" = install ]; then
  DEST="$HOME/Library/Screen Savers"
  mkdir -p "$DEST"
  rm -rf "$DEST/Drivey.saver"
  cp -R "$OUT" "$DEST/"
  echo "installed to $DEST/Drivey.saver"
  # The chooser caches each saver's tile once, as
  # sha256("<bundle path>-Drivey").png, and never reads the bundle again: an
  # install from before the thumbnail kept the blue spiral.  Drop our tile so
  # the next look at the list makes a new one.  The extension is left
  # running: stopping it under an open System Settings left an empty dark
  # tile that WallpaperAgent kept (2026-12-04).
  cache="$(getconf DARWIN_USER_CACHE_DIR)com.apple.wallpaper.extension.legacy/com.apple.wallpaper.legacy.thumbnails"
  key="$(printf '%s' "$DEST/Drivey.saver-Drivey" | shasum -a 256 | cut -d' ' -f1)"
  if [ -n "$key" ] && [ -f "$cache/$key.png" ]; then
    rm -f -- "$cache/$key.png"
    echo "cleared the chooser's cached tile; quit and reopen System Settings to see the new one"
  fi
  echo "Open System Settings > Wallpaper > Screen Saver and pick Drivey."
  echo "Logs: ~/Library/Containers/com.apple.ScreenSaver.Engine.legacyScreenSaver/Data/Library/Logs/Drivey/saver.log"
  echo "If it was already selected, the legacyScreenSaver process may need a nudge:"
  echo "  killall legacyScreenSaver 2>/dev/null; killall \"System Settings\" 2>/dev/null"
fi
