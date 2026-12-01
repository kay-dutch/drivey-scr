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
printf 'BNDL????' > "$OUT/Contents/PkgInfo"
codesign --force --sign - --timestamp=none "$OUT"
echo "built $OUT ($(lipo -archs "$OUT/Contents/MacOS/Drivey"))"

if [ "$mode" = install ]; then
  DEST="$HOME/Library/Screen Savers"
  mkdir -p "$DEST"
  rm -rf "$DEST/Drivey.saver"
  cp -R "$OUT" "$DEST/"
  echo "installed to $DEST/Drivey.saver"
  echo "Open System Settings > Wallpaper > Screen Saver and pick Drivey."
  echo "Logs: ~/Library/Containers/com.apple.ScreenSaver.Engine.legacyScreenSaver/Data/Library/Logs/Drivey/saver.log"
  echo "If it was already selected, the legacyScreenSaver process may need a nudge:"
  echo "  killall legacyScreenSaver 2>/dev/null; killall \"System Settings\" 2>/dev/null"
fi
