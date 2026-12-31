#!/usr/bin/env bash
# Builds the Rust engine for the phone or the simulator that Xcode is building for.
set -euo pipefail
cd "$(dirname "$0")"
# "xcodebuild ENGINE_READY=YES" uses the engine that is already in ios/build, on a Mac without Rust.
[[ "${ENGINE_READY:-}" == YES ]] && exit 0
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

# Xcode's settings are meant for the phone; cargo also compiles small programs for this Mac.
unset SDKROOT IPHONEOS_DEPLOYMENT_TARGET LIBRARY_PATH
export IPHONEOS_DEPLOYMENT_TARGET=17.0
OUT="build/engine-$PLATFORM_NAME"
mkdir -p "$OUT"
LIBS=()
for arch in $ARCHS; do
  case "$PLATFORM_NAME-$arch" in
    iphoneos-arm64) target=aarch64-apple-ios ;;
    iphonesimulator-arm64) target=aarch64-apple-ios-sim ;;
    iphonesimulator-x86_64) target=x86_64-apple-ios ;;
    *) echo "error: no engine for $PLATFORM_NAME $arch" && exit 1 ;;
  esac
  cargo build --release -p beam-mobile --target "$target" --manifest-path ../Cargo.toml
  LIBS+=("../target/$target/release/libbeam_mobile.a")
done
lipo -create "${LIBS[@]}" -output "$OUT/libbeam_mobile.a.new"
# Two targets build at once; a rename never leaves half a file.
mv "$OUT/libbeam_mobile.a.new" "$OUT/libbeam_mobile.a"
