#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -m) == arm64 ]] || { echo "Build on Apple silicon." >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=27.0
export G64_APPLE_NATIVE=1
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export CC=/usr/bin/clang CXX=/usr/bin/clang++ AR=/usr/bin/ar
LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
export CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=/usr/bin/clang
export RUSTFLAGS="-C target-cpu=apple-m1 -C link-arg=-Wl,-headerpad_max_install_names"
# SDL's embedded pkg-config parser splits its own install path at spaces.
CARGO_TARGET_DIR="${TMPDIR%/}/gopher64-$(pwd | cksum | cut -d' ' -f1)-xcode"
export SDKROOT LIBCLANG_PATH CARGO_TARGET_DIR
swift=(xcrun swiftc -swift-version 6 -target arm64-apple-macos27.0 -module-cache-path target/Modules -O -whole-module-optimization)
variant=user
out=target
features=(--no-default-features --features kosmickrisp)
unset G64_PROFILE_BUILD
if [[ ${1:-} == internal || ${1:-} == profile ]]; then
    variant=$1
    shift
    out="target/$variant"
    features=(--no-default-features --features internal-moltenvk)
    swift+=(-D G64_INTERNAL)
    if [[ "$variant" == profile ]]; then
        export G64_PROFILE_BUILD=1
        swift+=(-D G64_PROFILE)
    fi
fi
if [[ $# -gt 1 || ! ${1:-} =~ ^(swift|test|benchmark)?$ ]]; then
    echo "Usage: $0 [internal|profile] [swift|test|benchmark]" >&2
    exit 1
fi
mkdir -p "$out"
if [[ ${1:-} == benchmark ]]; then
    cargo test --locked --release --lib "${features[@]}" vector_kernel_timing -- --ignored --nocapture
    exit
fi
if [[ ${1:-} == test ]]; then
    cargo test --locked --release --lib "${features[@]}"
    "${swift[@]}" macOS/Shared/*.swift macOS/App/Library.swift macOS/Tests/*.swift -o "$out/MacTests"
    "$out/MacTests"
    exit
fi

if [[ "$variant" != user && ${1:-} != swift ]]; then
    molten="${MOLTENVK_LIB:-/opt/homebrew/opt/molten-vk/lib/libMoltenVK.dylib}"
    if [[ -z ${MOLTENVK_LIB:-} && ! -f "$molten" ]]; then
        # Also accept a Homebrew bottle unpacked in the build directory.
        for library in target/molten-vk/*/lib/libMoltenVK.dylib; do
            if [[ -f "$library" ]]; then molten="$library"; fi
        done
    fi
    if [[ ! -f "$molten" ]]; then
        echo "Install molten-vk with Homebrew or set MOLTENVK_LIB to libMoltenVK.dylib." >&2
        exit 1
    fi
fi
final="$out/Gopher64.app"
scratch=$(mktemp -d "$out"/.g64-build.XXXXXX)
app="$scratch/Gopher64.app"
if [[ ${1:-} == swift ]]; then
    codesign --verify --deep --strict "$final"
    python3 macOS/Dependencies/package.py check "$final/Contents" "$variant"
    cmp "$final/Contents/Resources/Core.h" macOS/Player/Core.h
    cmp "$final/Contents/Resources/Vulkan.lock.json" macOS/Dependencies/Vulkan.lock.json
    cmp "$final/Contents/Resources/build.json" target/vulkan/runtime/build.json
    ditto "$final" "$app"
fi
contents="$app/Contents"
frameworks="$contents/Frameworks"
bin="$contents/MacOS"
resources="$contents/Resources"
mkdir -p "$frameworks" "$bin" "$resources"
if [[ ${1:-} != swift ]]; then
    cargo build --jobs "${CARGO_BUILD_JOBS:-4}" --locked --release --lib "${features[@]}"
    cp "$CARGO_TARGET_DIR/release/libgopher64.dylib" "$frameworks/"
    libraries=(libgopher64.dylib)
    if [[ "$variant" != user ]]; then
        cp "$molten" "$frameworks/libMoltenVK.dylib"
        libraries+=(libMoltenVK.dylib)
        if [[ -f "$(dirname "$molten")/../LICENSE" ]]; then
            cp "$(dirname "$molten")/../LICENSE" "$resources/MoltenVK-LICENSE.txt"
        fi
    fi
    for name in "${libraries[@]}"; do
        chmod u+w "$frameworks/$name"
        install_name_tool -id "@rpath/$name" "$frameworks/$name"
        codesign -fs - "$frameworks/$name"
    done
    cp macOS/Player/Core.h "$resources/Core.h"
    python3 macOS/Dependencies/package.py record "$contents" "$variant"
    if [[ ! -f target/vulkan/runtime/build.json ]]; then
        python3 macOS/Dependencies/prepare.py
    fi
    python3 macOS/Dependencies/package.py stage "$contents" "$variant"
    cp LICENSE "$resources/LICENSE.txt"
    icon="$scratch/Gopher64.iconset"
    mkdir -p "$icon"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" data/icon/gopher64.png --out "$icon/icon_${size}x${size}.png" >/dev/null
        sips -z "$((size*2))" "$((size*2))" data/icon/gopher64.png --out "$icon/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil --convert icns "$icon" -o "$resources/Gopher64.icns"
fi
cp macOS/Info.plist "$contents/"
version=$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml)
plutil -replace CFBundleShortVersionString -string "$version" "$contents/Info.plist"
if [[ "$variant" != user ]]; then
    plutil -replace CFBundleIdentifier -string "io.github.PowerBeef.gopher64-metal.$variant" "$contents/Info.plist"
    plutil -replace CFBundleDisplayName -string "Gopher64 ($variant)" "$contents/Info.plist"
    plutil -remove CFBundleDocumentTypes "$contents/Info.plist"
fi
plutil -lint "$contents/Info.plist"
"${swift[@]}" -import-objc-header macOS/Player/Core.h macOS/Shared/*.swift macOS/Player/*.swift \
    -L "$frameworks" -lgopher64 -Xlinker -rpath -Xlinker '@executable_path/../Frameworks' -o "$bin/Gopher64Player"
"${swift[@]}" macOS/Shared/*.swift macOS/App/*.swift -o "$bin/Gopher64"
python3 macOS/Dependencies/package.py audit "$contents" "$variant"
codesign -fs - "$bin/Gopher64Player"
codesign -fs - "$app"
codesign --verify --deep --strict "$app"
# Retain the last good bundle until the entire replacement verifies.
if [[ -e "$final" ]]; then
    if [[ -e "$final/Contents/MacOS/portable_data" ]]; then
        echo "Refusing to replace an app containing portable saves" >&2
        exit 1
    fi
    mv "$final" "$scratch/previous.app"
fi
mv "$app" "$final" || { mv "$scratch/previous.app" "$final"; exit 1; }
python3 -c 'import shutil,sys; shutil.rmtree(sys.argv[1])' "$scratch"
echo "Built $PWD/$final"
