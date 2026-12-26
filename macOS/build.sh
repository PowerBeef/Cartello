#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -m) == arm64 ]] || { echo "Build on Apple silicon." >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=27.0
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
# Use the same Apple CPU and linker settings as direct Cargo checks.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
# SDL's embedded pkg-config parser splits its own install path at spaces.
CARGO_TARGET_DIR="${TMPDIR%/}/cartello-$(pwd | cksum | cut -d' ' -f1)-xcode"
export SDKROOT LIBCLANG_PATH CARGO_TARGET_DIR
swift=(xcrun swiftc -swift-version 6 -target arm64-apple-macos27.0 -module-cache-path target/Modules -O -whole-module-optimization)
variant=user
profile=release
out=target
features=(--no-default-features)
unset CARTELLO_PROFILE_BUILD
if [[ ${1:-} == internal || ${1:-} == profile ]]; then
    variant=$1
    shift
    out="target/$variant"
    features=(--no-default-features --features internal-moltenvk)
    swift+=(-D CARTELLO_INTERNAL)
    if [[ "$variant" == profile ]]; then
        export CARTELLO_PROFILE_BUILD=1
        swift+=(-D CARTELLO_PROFILE)
        profile=release-with-debug
        if [[ ${CARTELLO_TRIAL_UNORM:-0} == 1 ]]; then
            out=target/lab/unorm
        fi
    fi
fi
if [[ ${CARTELLO_DEV_SERVICES:-0} == 1 ]]; then
    [[ $variant == internal ]] || { echo "Developer services require the internal build." >&2; exit 1; }
    features+=(--features netplay,achievements,dev-usb)
fi
if [[ $# -gt 1 || ! ${1:-} =~ ^(swift|test|benchmark|benchmark-cpu)?$ ]]; then
    echo "Usage: $0 [internal|profile] [swift|test|benchmark|benchmark-cpu]" >&2
    exit 1
fi
mkdir -p "$out"
if [[ ${1:-} == benchmark-cpu ]]; then
    cargo test --locked --release --lib "${features[@]}" device::cpu::bench:: -- --ignored --nocapture --test-threads=1
    exit
fi
if [[ ${1:-} == benchmark ]]; then
    cargo test --locked --release --lib "${features[@]}" vector_kernel_timing -- --ignored --nocapture
    exit
fi
if [[ ${1:-} == test ]]; then
    cargo test --locked --release --lib "${features[@]}"
    "${swift[@]}" macOS/Shared/*.swift macOS/App/{Library,ROMAccess,LibraryLayout,FlashcartCatalog,CoverArt,UpdatePolicy}.swift macOS/Tests/*.swift -o "$out/MacTests"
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
final="$out/Cartello.app"
scratch=$(mktemp -d "$out"/.cartello-build.XXXXXX)
app="$scratch/Cartello.app"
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
    # TOML arrays append to the checked-in CPU and linker flags. Preserve spaces.
    remap=$(python3 -c 'import json, os
paths = [(os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo"), "/cargo-home"),
         (os.getcwd(), "/cartello"), (os.environ["CARGO_TARGET_DIR"], "/cargo-target")]
print("target.aarch64-apple-darwin.rustflags=" + json.dumps(
    ["--remap-path-prefix=" + os.path.realpath(p) + "=" + label for p, label in paths]))')
    cargo --config "$remap" build --jobs "${CARGO_BUILD_JOBS:-4}" --locked --profile "$profile" --lib "${features[@]}"
    cp "$CARGO_TARGET_DIR/$profile/libcartello.dylib" "$frameworks/"
    libraries=(libcartello.dylib)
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
        if [[ $variant != internal && $name == libcartello.dylib ]]; then
            ditto "$CARGO_TARGET_DIR/$profile/$name.dSYM" "$scratch/$name.dSYM"
        fi
    done
    cp macOS/Player/Core.h "$resources/Core.h"
    python3 macOS/Dependencies/package.py record "$contents" "$variant"
    if [[ ! -f target/vulkan/runtime/build.json ]]; then
        python3 macOS/Dependencies/prepare.py
    fi
    python3 macOS/Dependencies/package.py stage "$contents" "$variant"
    cp LICENSE "$resources/LICENSE.txt"
fi
# A Swift-only build inherits the previous bundle. Refresh the entire icon set
# alongside the other UI resources so small Finder and Dock sizes update too.
icon="$scratch/Cartello.iconset"
mkdir -p "$icon"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" data/icon/cartello.png --out "$icon/icon_${size}x${size}.png" >/dev/null
    if [[ $size != 512 ]]; then
        sips -z "$((size*2))" "$((size*2))" data/icon/cartello.png --out "$icon/icon_${size}x${size}@2x.png" >/dev/null
    fi
done
cp data/icon/cartello.png "$icon/icon_512x512@2x.png"
iconutil --convert icns "$icon" -o "$scratch/Cartello.icns"
cp "$scratch/Cartello.icns" "$resources/"
cp macOS/App/Controller.svg "$resources/"
cp macOS/Covers/FrontCovers.json "$resources/"
cp macOS/Covers/CoverCredits.txt "$resources/Licenses/"
cp macOS/Info.plist "$contents/"
version=$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml)
build_number=${CARTELLO_BUILD_NUMBER:-1}
[[ $build_number =~ ^[1-9][0-9]*$ ]] || { echo "Invalid Cartello build number" >&2; exit 1; }
plutil -replace CFBundleVersion -string "$build_number" "$contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$contents/Info.plist"
updater=()
if [[ "$variant" == user ]]; then
    python3 -B macOS/Dependencies/sparkle.py embed "$scratch/sdk" "$contents"
    updater=(-F "$scratch/sdk" -framework Sparkle -Xlinker -rpath -Xlinker '@executable_path/../Frameworks')
else
    plutil -replace CFBundleIdentifier -string "io.github.powerbeef.cartello.$variant" "$contents/Info.plist"
    plutil -replace CFBundleDisplayName -string "Cartello ($variant)" "$contents/Info.plist"
    plutil -remove CFBundleDocumentTypes "$contents/Info.plist"
fi
plutil -lint "$contents/Info.plist"
compile_app() {
    local module="$1"
    shift
    local debug_flags=()
    if [[ $variant == user ]]; then
        debug_flags=(-gline-tables-only)
    elif [[ $variant == profile ]]; then
        debug_flags=(-g -emit-executable -emit-module-path "$scratch/$module.swiftmodule")
    fi
    "${swift[@]}" ${debug_flags[@]+"${debug_flags[@]}"} "$@" -o "$bin/$module"
}
compile_app CartelloPlayer -import-objc-header macOS/Player/Core.h macOS/Shared/*.swift macOS/Player/*.swift \
    -L "$frameworks" -lcartello -Xlinker -rpath -Xlinker '@executable_path/../Frameworks'
compile_app Cartello macOS/Shared/*.swift macOS/App/*.swift ${updater[@]+"${updater[@]}"}
if [[ $variant != internal ]]; then
    for exe in CartelloPlayer Cartello; do
        mv "$bin/$exe.dSYM" "$scratch/"
        if [[ $variant == user ]]; then
            xcrun strip -S "$bin/$exe"
        fi
    done
    # Keep debug data out of the signed bundle. Retain earlier UUIDs for old traces.
    mkdir -p "$out/Symbols"
    for symbols in "$scratch"/*.dSYM; do
        name=$(basename "$symbols" .dSYM)
        image="$bin/$name"
        [[ $name != libcartello.dylib ]] || image="$frameworks/$name"
        uuid=$(xcrun dwarfdump --uuid "$image" | awk 'NR==1 {print $2}')
        [[ -n $uuid && $uuid == "$(xcrun dwarfdump --uuid "$symbols" | awk 'NR==1 {print $2}')" ]]
        ditto "$symbols" "$out/Symbols/$uuid.dSYM"
    done
fi
python3 macOS/Dependencies/package.py audit "$contents" "$variant"
codesign -fs - "$bin/CartelloPlayer"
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
