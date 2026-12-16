#!/usr/bin/env bash
# Build the CPU-only compiler tools into a private, cacheable directory.
set -euo pipefail
out=$(realpath -m "${1:?usage: build-rdna.sh OUTPUT_DIR}")
jobs=${BUILD_JOBS:-4}
mkdir -p "$out/lib"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

source_tree() {
    local dir=$1 url=$2 sha=$3
    if [[ -n ${ARCHIVE_DIR:-} ]]; then
        cp "$ARCHIVE_DIR/${url##*/}" "$dir.tar"
    else
        curl --retry 3 -fsSL "$url" -o "$dir.tar"
    fi
    echo "$sha  $dir.tar" | sha256sum --check
    mkdir -p "$dir"
    tar -xf "$dir.tar" --strip-components=1 -C "$dir"
}

source_tree tools https://codeload.github.com/KhronosGroup/SPIRV-Tools/tar.gz/refs/tags/v2026.4 \
    92df4c377603f086c3d2a1eb2bd9b8f883a73ca890fb939d78a0cecdcc01686c
source_tree tools/external/spirv-headers https://codeload.github.com/KhronosGroup/SPIRV-Headers/tar.gz/496543121ce6419f23d6fa5d7194ba66c36212d2 \
    a9bb9c48713245eacf97cc539b6f1d45405a92d8813f8b82e635f0a085ee9898
cmake -S tools -B validator -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DSPIRV_SKIP_TESTS=ON -DSPIRV_WERROR=OFF
cmake --build validator --target spirv-val -j "$jobs"
cp validator/tools/spirv-val "$out/"

source_tree drm https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz \
    ac5e74d157830eb8bee44c6a6bf3ad49774ef0dd2a72bdad74a8f20308b52a95
meson setup drm-build drm --prefix="$out" --libdir=lib --buildtype=release \
    -Dauto_features=disabled -Damdgpu=enabled -Dtests=false
ninja -C drm-build -j "$jobs" install

source_tree mesa https://archive.mesa3d.org/mesa-26.3.2.tar.xz \
    a517285df253e605b5f5cb3ed600c2b2d44540e32ce46aa118d244bec89b103d
export PKG_CONFIG_PATH="$out/lib/pkgconfig"
meson setup build mesa --buildtype=release --wrap-mode=nofallback \
    -Dvulkan-drivers=amd -Dgallium-drivers= -Dplatforms= -Dllvm=disabled \
    -Dglx=disabled -Degl=disabled -Dgbm=disabled -Dgles1=disabled -Dgles2=disabled \
    -Dopengl=false -Dvideo-codecs= -Dvalgrind=disabled -Dlibunwind=disabled \
    -Dspirv-tools=disabled -Dvulkan-layers= -Dtools=drm-shim
radv=src/amd/vulkan
shim=src/amd/drm-shim
ninja -C build -j "$jobs" "$radv/libvulkan_radeon.so" "$radv/radeon_devenv_icd.x86_64.json" \
    "$shim/libamdgpu_noop_drm_shim.so" "$shim/amdgpu_list_devices"
cp "build/$radv/libvulkan_radeon.so" "build/$shim/libamdgpu_noop_drm_shim.so" "$out/lib/"
cp "build/$shim/amdgpu_list_devices" "$out/"
sed 's|"library_path": ".*"|"library_path": "libvulkan_radeon.so"|' \
    "build/$radv/radeon_devenv_icd.x86_64.json" > "$out/radv.json"
