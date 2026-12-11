#!/usr/bin/env bash
set -euo pipefail
export PATH="$PATH:$HOME/.cargo/bin"
export CARGO_TARGET_DIR="$DERIVED_FILE_DIR/cargo"
profile=debug
flags=()
if [[ "$CONFIGURATION" != Debug ]]; then
    profile=release
    flags+=(--release)
fi

executables=()
for arch in $ARCHS; do
    if [[ "$PLATFORM_NAME" == iphoneos && "$arch" == arm64 ]]; then
        target=aarch64-apple-ios
    elif [[ "$PLATFORM_NAME" == iphonesimulator && "$arch" == arm64 ]]; then
        target=aarch64-apple-ios-sim
    elif [[ "$PLATFORM_NAME" == iphonesimulator && "$arch" == x86_64 ]]; then
        target=x86_64-apple-ios
    else
        echo "Unsupported iOS architecture: $PLATFORM_NAME $arch" >&2
        exit 1
    fi
    IPHONEOS_DEPLOYMENT_TARGET="$IPHONEOS_DEPLOYMENT_TARGET" cargo build --locked \
        --manifest-path "$SRCROOT/../Cargo.toml" --target "$target" --bin sora-mobile "${flags[@]}"
    executables+=("$CARGO_TARGET_DIR/$target/$profile/sora-mobile")
done
mkdir -p "$(dirname "$TARGET_BUILD_DIR/$EXECUTABLE_PATH")"
xcrun lipo -create "${executables[@]}" -output "$TARGET_BUILD_DIR/$EXECUTABLE_PATH"
